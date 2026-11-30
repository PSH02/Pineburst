use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

use crate::models::{
    AdversarialVerifyRequest, BurstComponent, BurstWidget, BurstWidgetKind, DecisionCardRequest,
    DispatchWorkerRequest, DispatchWorkerResponse, EscalationPolicy, ExecutionMode, HubEvent,
    OrchestrationAction, OrchestrationActionRequest, OrchestrationAttempt,
    OrchestrationLeverResult, OrchestrationPhase, OrchestrationPhaseRecord, OrchestrationRun,
    OrchestrationRunRequest, OrchestrationSubtask, OrchestrationSubtaskStatus, PineburstConfig,
    PlaybookConfig, RaceDispatchRequest, RunLeverRequest, StreamStatus, WorkerStatus, WorkerTier,
    WorkerView, WorktreePreflightRequest,
};
use crate::state::HubState;

fn tier_label(tier: WorkerTier) -> &'static str {
    match tier {
        WorkerTier::Heavy => "heavy",
        WorkerTier::Standard => "standard",
        WorkerTier::Fast => "fast",
    }
}

fn worker_status_label(status: WorkerStatus) -> &'static str {
    match status {
        WorkerStatus::Standby => "standby",
        WorkerStatus::Running => "running",
        WorkerStatus::Verifying => "verifying",
        WorkerStatus::Disabled => "disabled",
        WorkerStatus::Exhausted => "exhausted",
    }
}

fn collect_levers(state: &HubState, cfg: &PineburstConfig) -> Vec<BurstWidget> {
    let mut seen = HashSet::new();
    let mut levers: Vec<BurstWidget> = Vec::new();

    for entry in state.widgets.iter() {
        let w = entry.value();
        if w.kind == BurstWidgetKind::Lever {
            seen.insert(w.widget_id.clone());
            levers.push(w.clone());
        }
    }

    for preset in &cfg.levers {
        if preset.kind == BurstWidgetKind::Lever {
            let wid = preset
                .id
                .strip_prefix("lever:")
                .unwrap_or(&preset.id)
                .to_string();
            if !seen.contains(&wid) {
                seen.insert(wid);
                levers.push(crate::config::lever_widget_from_preset(preset));
            }
        }
    }

    levers.sort_by(|a, b| a.widget_id.cmp(&b.widget_id));
    levers
}

fn load_external_skill(workspace_root: &Path, raw_path: Option<&str>) -> Option<(String, String)> {
    let raw = raw_path?.trim();
    if raw.is_empty() {
        return None;
    }
    let candidate = Path::new(raw);
    let resolved = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        workspace_root.join(candidate)
    };
    let content = std::fs::read_to_string(&resolved).ok()?;
    if content.trim().is_empty() {
        return None;
    }
    Some((raw.to_string(), content))
}

fn resolve_playbook(cfg: &PineburstConfig, name: Option<&str>) -> Option<(String, PlaybookConfig)> {
    cfg.orchestration.resolve_playbook(name?)
}

/// The active playbook (set by `pine_orchestrate` / `pine_orchestrate_run`) resolved against
/// built-in + user playbooks. Used by `worker_id="auto"` routing.
pub fn active_playbook_config(state: &HubState) -> Option<(String, PlaybookConfig)> {
    let active = state
        .active_playbook
        .read()
        .expect("active_playbook lock poisoned")
        .clone()?;
    let cfg = state.config.read().expect("config lock poisoned");
    resolve_playbook(&cfg, Some(&active))
}

fn format_workers_section(
    workers: &[WorkerView],
    pool_enabled: bool,
    default_verify: Option<&str>,
) -> String {
    let mut out = String::new();
    out.push_str("## Standby Workers\n");
    out.push_str(&format!(
        "- Pool enabled: `{}` | Default verify_cmd: `{}`\n",
        pool_enabled,
        default_verify.unwrap_or("none")
    ));
    if workers.is_empty() {
        out.push_str("- (none registered; register workers via `pine_register_worker` or `.pineburst.json`)\n");
        return out;
    }
    for w in workers {
        out.push_str(&format!(
            "- `{}` ({}): role={}, tier=`{}`, auto_worktree=`{}`, verify_cmd=`{}`, status=`{}`\n",
            w.id,
            w.display_name,
            w.role,
            tier_label(w.tier),
            w.auto_worktree,
            w.verify_cmd.as_deref().unwrap_or("default"),
            worker_status_label(w.status),
        ));
    }
    out
}

fn format_levers_section(levers: &[BurstWidget]) -> String {
    let mut out = String::new();
    out.push_str("## Verification Levers\n");
    out.push_str("- Built-in deterministic levers: `lever:doc-lint`, `lever:repo-audit`, `lever:arch-guard`\n");
    if levers.is_empty() {
        out.push_str("- Custom workspace levers: (none registered)\n");
        return out;
    }
    for lever in levers {
        let buttons: Vec<String> = lever
            .components
            .iter()
            .filter_map(|c| match c {
                BurstComponent::Button {
                    id, label, command, ..
                } => Some(format!("`{id}` (\"{label}\": `{command}`)")),
            })
            .collect();
        let detail = if buttons.is_empty() {
            "no buttons".to_string()
        } else {
            buttons.join(", ")
        };
        out.push_str(&format!(
            "- `{}` ({}): {}\n",
            lever.widget_id, lever.title, detail
        ));
    }
    out
}

fn format_policies_section(cfg: &PineburstConfig) -> String {
    let guard = &cfg.architecture_guard;
    let gk = &cfg.gatekeeper;
    let mut out = String::new();
    out.push_str("## Architecture Guard & Gatekeeper Policies\n");
    out.push_str(&format!(
        "- Architecture Guard: enabled=`{}`, ratchet_diff_only=`{}`, max_file_lines_on_growth=`{}`\n",
        guard.enabled,
        guard.ratchet_diff_only,
        guard.max_file_lines_on_growth
    ));
    if !guard.canonical.is_empty() {
        let items: Vec<String> = guard
            .canonical
            .iter()
            .map(|c| format!("{} -> `{}`", c.topic, c.path))
            .collect();
        out.push_str(&format!("- Canonical paths: {}\n", items.join("; ")));
    }
    if !guard.do_not_mimic.is_empty() {
        let items: Vec<String> = guard
            .do_not_mimic
            .iter()
            .map(|d| {
                format!(
                    "`{}` (prefer `{}`: {})",
                    d.pattern, d.prefer_instead, d.reason
                )
            })
            .collect();
        out.push_str(&format!("- Do not mimic: {}\n", items.join("; ")));
    }
    if !guard.frozen_paths.is_empty() {
        out.push_str(&format!(
            "- Frozen paths: {}\n",
            guard.frozen_paths.join(", ")
        ));
    }
    if !guard.forbidden_imports.is_empty() {
        let items: Vec<String> = guard
            .forbidden_imports
            .iter()
            .map(|f| format!("`{}` -> `{}`", f.from, f.to))
            .collect();
        out.push_str(&format!("- Forbidden imports: {}\n", items.join(", ")));
    }
    out.push_str(&format!(
        "- Automatic safety: build concurrency={}, protected paths={}\n",
        gk.build_concurrency,
        gk.protected_paths.join(", ")
    ));
    out
}

fn format_playbook_line(name: &str, pb: &PlaybookConfig, is_active: bool) -> String {
    let marker = if is_active { " [ACTIVE]" } else { "" };
    let levers = if pb.required_levers.is_empty() {
        "none".to_string()
    } else {
        pb.required_levers.join("+")
    };
    format!(
        "- `{}`{}: mode={}, preferred_impl_tier={}, preferred_review_worker={}, force_worktree={}, run_adversarial={}, required_levers={}, escalation={}, require_doc_sync={}, prefer_minimal_diff={}, read_only={}",
        name,
        marker,
        pb.mode.map(|m| m.as_str()).unwrap_or("auto"),
        pb.preferred_impl_tier.map(tier_label).unwrap_or("any"),
        pb.preferred_review_worker.as_deref().unwrap_or("any"),
        pb.force_worktree.unwrap_or(false),
        pb.run_adversarial.unwrap_or(false),
        levers,
        pb.escalation_policy
            .map(|p| p.as_str().to_string())
            .unwrap_or_else(|| "default".to_string()),
        pb.require_doc_sync
            .map(|v| v.to_string())
            .unwrap_or_else(|| "default".to_string()),
        pb.prefer_minimal_diff
            .map(|v| v.to_string())
            .unwrap_or_else(|| "default".to_string()),
        pb.read_only.unwrap_or(false),
    )
}

/// Render all configured playbooks and the currently active playbook.
pub fn render_playbooks(state: &HubState) -> String {
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let active = state
        .active_playbook
        .read()
        .expect("active_playbook lock poisoned")
        .clone();

    let mut out = String::from("## Playbooks\n");
    if let Some(ref act) = active {
        out.push_str(&format!("- Active playbook: `{act}`\n"));
    } else {
        out.push_str("- Active playbook: `none`\n");
    }

    out.push_str(&format!(
        "- Default playbook: `{}` (built-ins: feature, bugfix, refactor, review; override under `orchestration.playbooks` in `.pineburst.json`)\n",
        cfg.orchestration.default_playbook
    ));
    let playbooks = cfg.orchestration.effective_playbooks();
    let mut keys: Vec<&String> = playbooks.keys().collect();
    keys.sort();
    for key in keys {
        let pb = &playbooks[key];
        let is_active = active
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case(key));
        out.push_str(&format_playbook_line(key, pb, is_active));
        out.push('\n');
    }
    out
}

/// Dynamically synthesize the 5-step Pineburst orchestration skill from live state & config.
/// Returns `(content, source, active_playbook)`.
pub fn render_orchestration_skill(state: &HubState) -> (String, String, Option<String>) {
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let pool = state.worker_pool_snapshot();
    let levers = collect_levers(state, &cfg);
    let active_playbook = state
        .active_playbook
        .read()
        .expect("active_playbook lock poisoned")
        .clone();
    let workspace_root = state.workspace_root();
    let external = load_external_skill(
        &workspace_root,
        cfg.orchestration.external_skill_path.as_deref(),
    );

    let source = if external.is_some() {
        "external".to_string()
    } else if !cfg.orchestration.custom_rules.is_empty() {
        "generated+custom".to_string()
    } else {
        "generated".to_string()
    };

    let mut out = String::new();
    out.push_str("# Pineburst Orchestration Protocol\n");
    out.push_str(&format!(
        "Enabled: `{}` | Escalation Policy: `{}` | Active Playbook: `{}`\n\n",
        cfg.orchestration.enabled,
        cfg.orchestration.default_escalation_policy,
        active_playbook.as_deref().unwrap_or("none")
    ));

    out.push_str("> Preferred entry point: `pine_orchestrate_run` executes this protocol as a Core state machine and stops before landing. The steps below are the manual fallback.\n\n");
    out.push_str("## 5-Step Protocol (Orient -> Coordinate -> Tiered Delegation -> Verify & Escalate -> Closeout)\n");
    out.push_str(&format!(
        "1. **Orient**: Run `pine_brief` (or `pine_catalog` / `pine_graph`) before opening raw files. Inspect `excluded_candidates` & `top_dirs` to avoid Silent Omission, heed `[STALE]` research warnings, and never copy `[DO NOT MIMIC — LEGACY]` patterns (consult `canonical_refs`).\n\
         2. **Coordinate**: Use isolated named-worker worktrees. Build verification slots and protected-path warnings are automatic.\n\
         3. **Tiered Delegation**: Delegate sub-tasks to Standby Workers matching task complexity (`fast` -> `standard` -> `heavy`) or `{}` for context/docs/audits. Prefer `auto_worktree` isolation when multiple edits run concurrently.\n\
         4. **Verify & Escalate**: Run registered Verification Levers (`pine_run_lever`) and built-in checks (`lever:arch-guard`, `lever:doc-lint`, `lever:repo-audit`). On failure, follow escalation policy `{}`.\n\
         5. **Closeout**: Persist non-trivial findings via `pine_research_save`, and post a verified summary to the Board (`pine_board_post`).\n\n",
        cfg.librarian.worker_id,
        cfg.orchestration.default_escalation_policy,
    ));

    out.push_str(&format_workers_section(
        &pool.workers,
        pool.enabled,
        pool.default_verify_cmd.as_deref(),
    ));
    out.push('\n');
    out.push_str(&format_levers_section(&levers));
    out.push('\n');
    out.push_str(&format_policies_section(&cfg));
    out.push('\n');

    if let Some((ext_path, ext_content)) = external {
        out.push_str(&format!("## External Skill ({ext_path})\n"));
        out.push_str(ext_content.trim());
        out.push_str("\n\n");
    }

    if !cfg.orchestration.custom_rules.is_empty() {
        out.push_str("## Custom Rules\n");
        for rule in &cfg.orchestration.custom_rules {
            out.push_str(&format!("- {rule}\n"));
        }
        out.push('\n');
    }

    out.push_str(&render_playbooks(state));
    out.push('\n');
    out.push_str(&render_active_run_section(state));

    (out, source, active_playbook)
}

/// Render an orchestration prompt for MCP `pine_orchestrate`, updating `state.active_playbook`
/// when `task_type` is provided.
pub fn render_orchestrate_prompt(
    state: &HubState,
    task_type: Option<&str>,
    goal: Option<&str>,
) -> String {
    if let Some(tt) = task_type.map(str::trim).filter(|s| !s.is_empty()) {
        let canonical_name = {
            let cfg = state.config.read().expect("config lock poisoned");
            resolve_playbook(&cfg, Some(tt))
                .map(|(k, _)| k)
                .unwrap_or_else(|| tt.to_string())
        };
        *state
            .active_playbook
            .write()
            .expect("active_playbook lock poisoned") = Some(canonical_name);
    }

    let (skill_content, source, active_playbook) = render_orchestration_skill(state);
    let cfg = state.config.read().expect("config lock poisoned").clone();

    let mut out = String::new();
    out.push_str("# Pineburst Orchestration Session\n");
    if let Some(g) = goal.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!("- **Goal**: {g}\n"));
    }
    if let Some(ref pb_name) = active_playbook {
        if let Some((_, pb_cfg)) = resolve_playbook(&cfg, Some(pb_name)) {
            out.push_str(&format!(
                "- **Active Playbook**: `{}` (impl_tier={}, review_worker={}, doc_sync={}, minimal_diff={})\n",
                pb_name,
                pb_cfg.preferred_impl_tier.map(tier_label).unwrap_or("any"),
                pb_cfg.preferred_review_worker.as_deref().unwrap_or("any"),
                pb_cfg
                    .require_doc_sync
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "default".to_string()),
                pb_cfg
                    .prefer_minimal_diff
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "default".to_string()),
            ));
        } else {
            out.push_str(&format!(
                "- **Active Playbook**: `{pb_name}` (ad-hoc task type)\n"
            ));
        }
    }
    out.push_str(&format!("- **Skill Source**: `{source}`\n\n"));
    if cfg.git.auto_branch {
        out.push_str(&format!(
            "- **Git Auto-Branch**: `enabled` (prefix=`{}`, base={}). Call `pine_ensure_branch` before editing if the workspace is on a base branch.\n\n",
            cfg.git.branch_prefix,
            cfg.git.base_branches.join("/")
        ));
    }
    out.push_str(&skill_content);
    out
}

/// Concise 5-line orchestration hint embedded in `BriefingPackage.orchestration_hint`
/// for non-prompt MCP clients.
pub fn render_hint(state: &HubState) -> String {
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let pool = state.worker_pool_snapshot();
    let levers = collect_levers(state, &cfg);
    let active_playbook = state
        .active_playbook
        .read()
        .expect("active_playbook lock poisoned")
        .clone();

    let worker_summary = if pool.workers.is_empty() {
        format!("none (librarian={})", cfg.librarian.worker_id)
    } else {
        pool.workers
            .iter()
            .map(|w| {
                format!(
                    "{}:{}:{}",
                    w.id,
                    tier_label(w.tier),
                    worker_status_label(w.status)
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };

    let mut lever_ids: Vec<String> = vec![
        "lever:arch-guard".to_string(),
        "lever:doc-lint".to_string(),
        "lever:repo-audit".to_string(),
    ];
    for l in levers {
        if !lever_ids.contains(&l.widget_id) {
            lever_ids.push(l.widget_id);
        }
    }

    let line1 = format!(
        "1. Protocol: pine_orchestrate_run (Orient -> Plan -> Execute -> Verify -> Escalate -> Adversarial -> Decision) or manual pine_brief -> Delegate -> Verify -> Closeout [playbook={}]",
        active_playbook.as_deref().unwrap_or("none")
    );
    let line2 = format!(
        "2. Workers (pool_enabled={}): {}",
        pool.enabled, worker_summary
    );
    let line3 = format!(
        "3. Levers: {} | default_verify_cmd={}",
        lever_ids.join(", "),
        pool.default_verify_cmd.as_deref().unwrap_or("none")
    );
    let line4 = format!(
        "4. Guard: max_growth={} lines, escalation={}",
        cfg.architecture_guard.max_file_lines_on_growth,
        cfg.orchestration.default_escalation_policy
    );
    let line5 = if cfg.git.auto_branch {
        format!(
            "5. Git & Closeout: call pine_ensure_branch before editing on {}; save findings (pine_research_save), post summary (pine_board_post)",
            cfg.git.base_branches.join("/")
        )
    } else {
        "5. Closeout: save findings (pine_research_save), post summary (pine_board_post)"
            .to_string()
    };

    format!("{line1}\n{line2}\n{line3}\n{line4}\n{line5}")
}

// ============================================================================
// Core Orchestration Engine (v2.1): state machine
//   Orient -> Plan -> Execute -> Verify -> (Escalating) -> Adversarial -> Decision
//   -> AwaitingApproval | ReadyToLand | Failed | Cancelled
//
// Safety: the engine never lands, discards, or runs destructive levers. It stops at
// AwaitingApproval / ReadyToLand and leaves landing to an explicit, confirmed user action.
// Worker process and build-slot lifetimes govern cancellation cleanup.
// ============================================================================

const MAX_ATTEMPTS_PER_SUBTASK: usize = 4;
const WORKER_IDLE_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const FAILURE_LOG_MAX_CHARS: usize = 2_000;
const DIFF_MAX_CHARS: usize = 4_000;

/// Identity used to associate worker turns and Board messages with their run.
pub fn orchestrator_agent_id(run_id: &str) -> String {
    format!("orchestrator:{run_id}")
}

/// All runs, newest first.
pub fn list_runs(state: &HubState) -> Vec<OrchestrationRun> {
    let mut runs: Vec<OrchestrationRun> = state
        .orchestration_runs
        .iter()
        .map(|e| e.value().clone())
        .collect();
    runs.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    runs.truncate(50);
    runs
}

pub fn get_run(state: &HubState, run_id: &str) -> Option<OrchestrationRun> {
    state
        .orchestration_runs
        .get(run_id)
        .map(|r| r.value().clone())
}

/// The most recent run that is still executing; otherwise the most recent run.
pub fn active_run(state: &HubState) -> Option<OrchestrationRun> {
    let runs = list_runs(state);
    runs.iter()
        .find(|r| !r.phase.is_stopped())
        .cloned()
        .or_else(|| runs.into_iter().next())
}

fn update_run<F: FnOnce(&mut OrchestrationRun)>(
    state: &HubState,
    run_id: &str,
    f: F,
) -> Option<OrchestrationRun> {
    let snapshot = {
        let mut entry = state.orchestration_runs.get_mut(run_id)?;
        f(&mut entry);
        entry.updated_at = Utc::now();
        entry.clone()
    };
    state.emit(HubEvent::OrchestrationUpdated(snapshot.clone()));
    Some(snapshot)
}

fn is_cancelled(state: &HubState, run_id: &str) -> bool {
    state.orchestration_cancelled.contains_key(run_id)
}

/// Transition a run to `phase` and broadcast it. A cancelled run never leaves `Cancelled`.
fn set_phase(
    state: &HubState,
    run_id: &str,
    phase: OrchestrationPhase,
    note: Option<String>,
) -> bool {
    let mut applied = false;
    update_run(state, run_id, |r| {
        if r.phase == OrchestrationPhase::Cancelled && phase != OrchestrationPhase::Cancelled {
            return;
        }
        let same_as_last = r.history.last().is_some_and(|h| h.phase == phase);
        r.phase = phase;
        if !same_as_last || note.is_some() {
            r.history.push(OrchestrationPhaseRecord {
                phase,
                entered_at: Utc::now(),
                note,
            });
        }
        if phase.is_stopped() {
            r.finished_at = Some(Utc::now());
        } else {
            r.finished_at = None;
        }
        applied = true;
    });
    applied
}

fn add_warning(state: &HubState, run_id: &str, warning: impl Into<String>) {
    let warning = warning.into();
    update_run(state, run_id, |r| {
        if !r.warnings.contains(&warning) {
            r.warnings.push(warning);
        }
    });
}

fn update_subtask<F: FnOnce(&mut OrchestrationSubtask)>(
    state: &HubState,
    run_id: &str,
    idx: usize,
    f: F,
) -> Option<OrchestrationSubtask> {
    let mut out = None;
    update_run(state, run_id, |r| {
        if let Some(st) = r.subtasks.get_mut(idx) {
            f(st);
            out = Some(st.clone());
        }
    });
    out
}

fn tail_chars(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let skip = count - max;
    format!("…{}", text.chars().skip(skip).collect::<String>())
}

fn head_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    format!("{}…", text.chars().take(max).collect::<String>())
}

/// Resolved, immutable plan shared by every subtask of a run.
#[derive(Debug, Clone)]
struct RunPlan {
    run_id: String,
    playbook_name: String,
    playbook: PlaybookConfig,
    mode: ExecutionMode,
    policy: EscalationPolicy,
    verify_cmd: Option<String>,
    acceptance_criteria: Option<String>,
    focus_paths: Vec<String>,
    start_tier: WorkerTier,
    read_only: bool,
    force_worktree: bool,
    max_parallel: usize,
}

impl RunPlan {
    fn requested_by(&self) -> String {
        orchestrator_agent_id(&self.run_id)
    }
}

fn infer_playbook_from_goal(goal: &str) -> Option<&'static str> {
    let lower = goal.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    if has(&["review", "audit", "리뷰", "검토"]) {
        Some("review")
    } else if has(&["refactor", "restructure", "리팩터", "리팩토"]) {
        Some("refactor")
    } else if has(&["bug", "fix", "crash", "regression", "버그", "수정", "고쳐"]) {
        Some("bugfix")
    } else {
        None
    }
}

fn resolve_plan(
    cfg: &PineburstConfig,
    run: &OrchestrationRun,
    task_type: Option<&str>,
    mode_override: Option<ExecutionMode>,
) -> (String, PlaybookConfig, ExecutionMode, EscalationPolicy) {
    let requested = task_type
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| infer_playbook_from_goal(&run.goal).map(str::to_string))
        .unwrap_or_else(|| cfg.orchestration.default_playbook.clone());
    let (name, playbook) = resolve_playbook(cfg, Some(&requested))
        .or_else(|| resolve_playbook(cfg, Some(&cfg.orchestration.default_playbook)))
        .unwrap_or_else(|| (requested.clone(), PlaybookConfig::default()));
    let mode = mode_override
        .or(playbook.mode)
        .unwrap_or(if run.subtasks.len() > 1 {
            ExecutionMode::ParallelSubtasks
        } else {
            ExecutionMode::Single
        });
    let policy = playbook
        .escalation_policy
        .unwrap_or(cfg.orchestration.default_escalation_policy);
    (name, playbook, mode, policy)
}

fn build_plan(cfg: &PineburstConfig, run: &OrchestrationRun) -> RunPlan {
    let (name, playbook, _, _) = resolve_plan(cfg, run, Some(&run.playbook), Some(run.mode));
    let read_only = playbook.read_only.unwrap_or(false);
    RunPlan {
        run_id: run.run_id.clone(),
        playbook_name: name,
        start_tier: playbook.preferred_impl_tier.unwrap_or(WorkerTier::Standard),
        read_only,
        force_worktree: !read_only && playbook.force_worktree.unwrap_or(false),
        playbook,
        mode: run.mode,
        policy: run.escalation_policy,
        verify_cmd: run.verify_cmd.clone(),
        acceptance_criteria: run.acceptance_criteria.clone(),
        focus_paths: run.focus_paths.clone(),
        max_parallel: cfg.orchestration.max_parallel_tasks.max(1) as usize,
    }
}

/// Enabled, non-exhausted workers (empty when the pool master switch is off).
fn eligible_workers(state: &HubState) -> Vec<WorkerView> {
    let pool_enabled = *state
        .worker_pool_enabled
        .read()
        .expect("worker_pool_enabled lock poisoned");
    if !pool_enabled {
        return Vec::new();
    }
    let mut workers: Vec<WorkerView> = state
        .workers
        .iter()
        .map(|e| e.value().clone())
        .filter(|w| {
            w.enabled && !matches!(w.status, WorkerStatus::Disabled | WorkerStatus::Exhausted)
        })
        .collect();
    workers.sort_by(|a, b| a.id.cmp(&b.id));
    workers
}

fn tier_fallback_order(tier: WorkerTier) -> [WorkerTier; 3] {
    match tier {
        WorkerTier::Fast => [WorkerTier::Fast, WorkerTier::Standard, WorkerTier::Heavy],
        WorkerTier::Standard => [WorkerTier::Standard, WorkerTier::Heavy, WorkerTier::Fast],
        WorkerTier::Heavy => [WorkerTier::Heavy, WorkerTier::Standard, WorkerTier::Fast],
    }
}

fn higher_tiers(tier: WorkerTier) -> &'static [WorkerTier] {
    match tier {
        WorkerTier::Fast => &[WorkerTier::Standard, WorkerTier::Heavy],
        WorkerTier::Standard => &[WorkerTier::Heavy],
        WorkerTier::Heavy => &[],
    }
}

fn pick_exact_tier(workers: &[WorkerView], tier: WorkerTier) -> Option<WorkerView> {
    workers
        .iter()
        .filter(|w| w.tier == tier)
        .min_by_key(|w| (w.status != WorkerStatus::Standby, w.id.clone()))
        .cloned()
}

/// Initial worker for a subtask: reviewer for read-only playbooks, otherwise the nearest tier.
fn pick_initial_worker(state: &HubState, plan: &RunPlan, task: &str) -> Option<WorkerView> {
    let workers = eligible_workers(state);
    if workers.is_empty() {
        return None;
    }
    if plan.read_only {
        if let Some(pref) = plan.playbook.preferred_review_worker.as_deref() {
            if let Ok(w) = crate::worker_pool::resolve_target_worker(state, pref, task) {
                if workers.iter().any(|e| e.id == w.id) {
                    return Some(w);
                }
            }
        }
    }
    tier_fallback_order(plan.start_tier)
        .iter()
        .find_map(|t| pick_exact_tier(&workers, *t))
}

/// Next-tier worker for escalation (strictly higher tier), if any.
fn pick_escalation_worker(state: &HubState, from: WorkerTier) -> Option<WorkerView> {
    let workers = eligible_workers(state);
    higher_tiers(from)
        .iter()
        .find_map(|t| pick_exact_tier(&workers, *t))
}

fn worker_family(w: &WorkerView) -> String {
    w.model_family
        .clone()
        .map(|f| f.to_ascii_lowercase())
        .unwrap_or_else(|| crate::worker_pool::infer_model_family(None, &w.id, &w.runner))
}

/// Up to 3 racers; distinct model families first. `require_distinct_families` demands >= 2 families.
fn pick_race_workers(state: &HubState, require_distinct_families: bool) -> Vec<WorkerView> {
    let workers = eligible_workers(state);
    let mut picked: Vec<WorkerView> = Vec::new();
    let mut families = HashSet::new();
    for w in &workers {
        if families.insert(worker_family(w)) {
            picked.push(w.clone());
        }
        if picked.len() >= 3 {
            break;
        }
    }
    if require_distinct_families {
        return if picked.len() >= 2 {
            picked
        } else {
            Vec::new()
        };
    }
    for w in &workers {
        if picked.len() >= 2 {
            break;
        }
        if !picked.iter().any(|p| p.id == w.id) {
            picked.push(w.clone());
        }
    }
    if picked.len() >= 2 {
        picked
    } else {
        Vec::new()
    }
}

async fn wait_worker_idle(state: &HubState, worker_id: &str, run_id: &str) -> bool {
    let started = std::time::Instant::now();
    loop {
        if is_cancelled(state, run_id) {
            return false;
        }
        let busy = state
            .workers
            .get(worker_id)
            .is_some_and(|w| matches!(w.status, WorkerStatus::Running | WorkerStatus::Verifying));
        if !busy {
            return true;
        }
        if started.elapsed() > WORKER_IDLE_TIMEOUT {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn build_subtask_prompt(
    plan: &RunPlan,
    task: &str,
    related_path: Option<&str>,
    escalation: Option<&str>,
) -> String {
    let mut out = String::from(task.trim());
    out.push_str(&format!(
        "\n\n[Pineburst Orchestration] run={} playbook={}",
        plan.run_id, plan.playbook_name
    ));
    let mut paths: Vec<&str> = plan.focus_paths.iter().map(String::as_str).collect();
    if let Some(p) = related_path.filter(|p| !p.trim().is_empty()) {
        if !paths.contains(&p) {
            paths.push(p);
        }
    }
    if !paths.is_empty() {
        out.push_str(&format!("\n- Focus paths: {}", paths.join(", ")));
    }
    if plan.read_only {
        out.push_str("\n- READ-ONLY review: do not modify files. Report findings, risks, and suggested fixes.");
    }
    if plan.playbook.prefer_minimal_diff.unwrap_or(false) {
        out.push_str("\n- Keep the diff minimal: fix the root cause without unrelated changes.");
    }
    if plan.playbook.require_doc_sync.unwrap_or(false) && !plan.read_only {
        out.push_str("\n- Keep docs in sync: update README/docs/comments that describe the changed behavior.");
    }
    if let Some(limit) = plan.playbook.max_diff_lines {
        out.push_str(&format!("\n- Stay under {limit} changed lines."));
    }
    if let Some(esc) = escalation {
        out.push_str("\n\n");
        out.push_str(esc);
    }
    out
}

fn git_diff_text(worktree: &str) -> String {
    let output = std::process::Command::new("git")
        .args(["diff", "HEAD"])
        .current_dir(worktree)
        .output();
    match output {
        Ok(out) if out.status.success() => {
            head_chars(&String::from_utf8_lossy(&out.stdout), DIFF_MAX_CHARS)
        }
        _ => String::new(),
    }
}

fn escalation_context(
    from_worker: &str,
    from_tier: WorkerTier,
    failure_log: &str,
    worktree: Option<&str>,
) -> String {
    let mut out = format!(
        "[Escalation from {from_worker} ({})]\nThe previous attempt failed. Failure log:\n{}\n",
        tier_label(from_tier),
        tail_chars(failure_log.trim(), FAILURE_LOG_MAX_CHARS)
    );
    if let Some(diff) = worktree.map(git_diff_text).filter(|d| !d.trim().is_empty()) {
        out.push_str(&format!("\nPrevious attempt diff:\n```diff\n{diff}\n```\n"));
    }
    out.push_str("Fix the failure. Keep what was correct; do not repeat the same mistake.");
    out
}

fn failure_log_of(resp: Option<&DispatchWorkerResponse>, err: Option<&str>) -> String {
    let mut parts = Vec::new();
    if let Some(e) = err {
        parts.push(e.to_string());
    }
    if let Some(r) = resp {
        parts.push(format!("status={}", r.status));
        if let Some(reason) = r.reason.as_deref() {
            parts.push(reason.to_string());
        }
        if let Some(v) = r.verify_output.as_deref() {
            if r.reason.as_deref() != Some(v) {
                parts.push(v.to_string());
            }
        }
    }
    if parts.is_empty() {
        "unknown failure".to_string()
    } else {
        parts.join("\n")
    }
}

fn response_passed(resp: &DispatchWorkerResponse) -> bool {
    matches!(resp.status.as_str(), "verified" | "done")
}

/// Dispatch one attempt to an explicit worker, waiting for it to be idle first.
async fn dispatch_attempt(
    state: &Arc<HubState>,
    plan: &RunPlan,
    worker: &WorkerView,
    task_text: String,
) -> Result<DispatchWorkerResponse, String> {
    let mut last_err = String::new();
    for _ in 0..3 {
        if !wait_worker_idle(state, &worker.id, &plan.run_id).await {
            return Err(if is_cancelled(state, &plan.run_id) {
                "cancelled".to_string()
            } else {
                format!("Worker '{}' stayed busy", worker.id)
            });
        }
        if is_cancelled(state, &plan.run_id) {
            return Err("cancelled".into());
        }
        let req = DispatchWorkerRequest {
            worker_id: worker.id.clone(),
            model_id: None,
            keep_worktree: None,
            task: task_text.clone(),
            related_path: None,
            wait_for_result: Some(true),
            requested_by: Some(plan.requested_by()),
            verify_cmd: plan.verify_cmd.clone(),
            acceptance_criteria: plan.acceptance_criteria.clone(),
            force_worktree: Some(plan.force_worktree),
            max_diff_lines: plan.playbook.max_diff_lines,
        };
        match crate::worker_pool::dispatch_worker(state.clone(), req).await {
            Ok(resp) => return Ok(resp),
            Err(err) if err.contains("already running") => {
                last_err = err;
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            Err(err) => return Err(err),
        }
    }
    Err(last_err)
}

fn apply_response_to_subtask(
    state: &HubState,
    st: &mut OrchestrationSubtask,
    worker: &WorkerView,
    resp: &DispatchWorkerResponse,
) {
    st.worker_id = Some(
        resp.delegated_to
            .clone()
            .unwrap_or_else(|| worker.id.clone()),
    );
    st.tier = Some(worker.tier);
    st.job_id = resp.job_id.clone();
    st.verified = resp.verified.unwrap_or(false);
    st.diff_stat = resp.diff_stat.clone();
    st.changed_files = resp.changed_files.clone();
    st.summary = resp.summary.clone();
    st.error = resp.reason.clone();
    if let Some(job) = resp
        .job_id
        .as_deref()
        .and_then(|id| state.worker_jobs.get(id).map(|j| j.value().clone()))
    {
        st.worktree_path = job.worktree_path.clone();
        st.branch_name = job.branch_name.clone();
    }
}

enum SubtaskStart {
    Fresh,
    Escalate { failure_log: String },
}

/// Execute one subtask, escalating per policy. Returns true when it passed.
async fn execute_subtask(
    state: Arc<HubState>,
    plan: Arc<RunPlan>,
    idx: usize,
    start: SubtaskStart,
) -> bool {
    let run_id = plan.run_id.clone();
    let Some(subtask) = get_run(&state, &run_id).and_then(|r| r.subtasks.get(idx).cloned()) else {
        return false;
    };

    let previous_worker = subtask
        .worker_id
        .as_deref()
        .and_then(|id| state.workers.get(id).map(|w| w.value().clone()));

    let is_fresh = matches!(start, SubtaskStart::Fresh);
    let (mut worker, mut escalation): (WorkerView, Option<String>) = match start {
        SubtaskStart::Fresh => match pick_initial_worker(&state, &plan, &subtask.task) {
            Some(w) => (w, None),
            None => {
                update_subtask(&state, &run_id, idx, |st| {
                    st.status = OrchestrationSubtaskStatus::Failed;
                    st.error = Some("No eligible worker available".to_string());
                });
                return false;
            }
        },
        SubtaskStart::Escalate { failure_log } => {
            let from_tier = subtask.tier.unwrap_or(plan.start_tier);
            let from_id = subtask
                .worker_id
                .clone()
                .unwrap_or_else(|| "unknown".to_string());
            let ctx = escalation_context(
                &from_id,
                from_tier,
                &failure_log,
                subtask.worktree_path.as_deref(),
            );
            let next = pick_escalation_worker(&state, from_tier)
                .or(previous_worker)
                .or_else(|| pick_initial_worker(&state, &plan, &subtask.task));
            match next {
                Some(w) => (w, Some(ctx)),
                None => {
                    update_subtask(&state, &run_id, idx, |st| {
                        st.status = OrchestrationSubtaskStatus::Failed;
                        st.error = Some("No eligible worker available for escalation".to_string());
                    });
                    return false;
                }
            }
        }
    };

    if !is_fresh
        && state
            .config
            .read()
            .unwrap()
            .orchestration
            .reset_worktree_on_retry
    {
        if let Some(path) = subtask.worktree_path.as_deref() {
            if let Err(err) = crate::retry::reset_failed_attempt(&state, Path::new(path)) {
                add_warning(&state, &run_id, err);
                return false;
            }
        }
    }
    let mut retried_same_worker = false;
    for _attempt in 0..MAX_ATTEMPTS_PER_SUBTASK {
        if is_cancelled(&state, &run_id) {
            update_subtask(&state, &run_id, idx, |st| {
                st.status = OrchestrationSubtaskStatus::Cancelled
            });
            return false;
        }
        update_subtask(&state, &run_id, idx, |st| {
            st.status = OrchestrationSubtaskStatus::Running;
            st.worker_id = Some(worker.id.clone());
            st.tier = Some(worker.tier);
        });

        let task_text = build_subtask_prompt(
            &plan,
            &subtask.task,
            subtask.related_path.as_deref(),
            escalation.as_deref(),
        );
        let result = dispatch_attempt(&state, &plan, &worker, task_text).await;

        if is_cancelled(&state, &run_id) {
            update_subtask(&state, &run_id, idx, |st| {
                st.status = OrchestrationSubtaskStatus::Cancelled
            });
            return false;
        }

        let (passed, failure_log) = match &result {
            Ok(resp) => {
                let passed = response_passed(resp);
                let attempt_worker = worker.clone();
                let resp_clone = resp.clone();
                let st_state = state.clone();
                update_subtask(&state, &run_id, idx, move |st| {
                    apply_response_to_subtask(&st_state, st, &attempt_worker, &resp_clone);
                    st.attempts.push(OrchestrationAttempt {
                        worker_id: attempt_worker.id.clone(),
                        tier: attempt_worker.tier,
                        job_id: resp_clone.job_id.clone(),
                        race_id: None,
                        status: resp_clone.status.clone(),
                        reason: resp_clone.reason.clone(),
                    });
                    st.status = if passed {
                        if st.verified {
                            OrchestrationSubtaskStatus::Verified
                        } else {
                            OrchestrationSubtaskStatus::Done
                        }
                    } else {
                        OrchestrationSubtaskStatus::Failed
                    };
                });
                (passed, failure_log_of(Some(resp), None))
            }
            Err(err) => {
                let err_text = err.clone();
                let attempt_worker = worker.clone();
                update_subtask(&state, &run_id, idx, move |st| {
                    st.status = OrchestrationSubtaskStatus::Failed;
                    st.error = Some(err_text.clone());
                    st.attempts.push(OrchestrationAttempt {
                        worker_id: attempt_worker.id.clone(),
                        tier: attempt_worker.tier,
                        job_id: None,
                        race_id: None,
                        status: "error".to_string(),
                        reason: Some(err_text),
                    });
                });
                (false, failure_log_of(None, Some(err)))
            }
        };

        let failures = update_subtask(&state, &run_id, idx, |st| {
            if passed {
                st.consecutive_failures = 0;
            } else {
                st.consecutive_failures += result
                    .as_ref()
                    .ok()
                    .and_then(|r| r.verify_attempts)
                    .unwrap_or(1)
                    .max(1);
            }
        })
        .map(|s| s.consecutive_failures)
        .unwrap_or(0);
        if passed {
            return true;
        }
        let threshold = state
            .config
            .read()
            .unwrap()
            .orchestration
            .thrashing_failure_threshold
            .max(1);

        let current = get_run(&state, &run_id).and_then(|r| r.subtasks.get(idx).cloned());
        let worktree = current.as_ref().and_then(|c| c.worktree_path.clone());
        let failed_diff = worktree.as_deref().map(git_diff_text).unwrap_or_default();
        let failure_log = format!(
            "{failure_log}\nFailed diff summary:\n{}",
            head_chars(&failed_diff, 6000)
        );
        if state
            .config
            .read()
            .unwrap()
            .orchestration
            .reset_worktree_on_retry
        {
            if let Some(path) = worktree.as_deref() {
                if let Err(err) = crate::retry::reset_failed_attempt(&state, Path::new(path)) {
                    add_warning(&state, &run_id, format!("Clean rollback failed: {err}"));
                    return false;
                }
            }
        }

        if failures >= threshold {
            add_warning(&state, &run_id, format!("Subtask {} failed {failures} consecutive attempts. Escalate, steer, or cancel.", subtask.subtask_id));
            return false;
        }

        match plan.policy {
            EscalationPolicy::FailFast => return false,
            EscalationPolicy::RaceFallback => {
                set_phase(
                    &state,
                    &run_id,
                    OrchestrationPhase::Escalating,
                    Some(format!("race_fallback for subtask {}", idx + 1)),
                );
                let racers = pick_race_workers(&state, true);
                if racers.len() >= 2 {
                    let ctx = escalation_context(
                        &worker.id,
                        worker.tier,
                        &failure_log,
                        worktree.as_deref(),
                    );
                    return execute_subtask_race(&state, &plan, idx, racers, Some(ctx)).await;
                }
                add_warning(
                    &state,
                    &run_id,
                    "race_fallback needs 2 workers from different model families; fell back to tier escalation",
                );
            }
            EscalationPolicy::RetryThenEscalate => {}
        }

        set_phase(
            &state,
            &run_id,
            OrchestrationPhase::Escalating,
            Some(format!(
                "subtask {} failed on {} ({})",
                idx + 1,
                worker.id,
                tier_label(worker.tier)
            )),
        );
        let ctx = escalation_context(&worker.id, worker.tier, &failure_log, worktree.as_deref());
        if let Some(next) = pick_escalation_worker(&state, worker.tier) {
            worker = next;
            escalation = Some(ctx);
        } else if !retried_same_worker {
            retried_same_worker = true;
            escalation = Some(ctx);
        } else {
            return false;
        }
        set_phase(&state, &run_id, OrchestrationPhase::Execute, None);
    }
    false
}

/// Race several workers on one subtask; keep the best passing candidate (never selects/lands).
async fn execute_subtask_race(
    state: &Arc<HubState>,
    plan: &RunPlan,
    idx: usize,
    racers: Vec<WorkerView>,
    escalation: Option<String>,
) -> bool {
    let run_id = plan.run_id.clone();
    let Some(subtask) = get_run(state, &run_id).and_then(|r| r.subtasks.get(idx).cloned()) else {
        return false;
    };
    for w in &racers {
        if !wait_worker_idle(state, &w.id, &run_id).await {
            update_subtask(state, &run_id, idx, |st| {
                st.status = OrchestrationSubtaskStatus::Cancelled
            });
            return false;
        }
    }
    update_subtask(state, &run_id, idx, |st| {
        st.status = OrchestrationSubtaskStatus::Running
    });
    let goal = build_subtask_prompt(
        plan,
        &subtask.task,
        subtask.related_path.as_deref(),
        escalation.as_deref(),
    );
    let race = crate::worker_pool::dispatch_race(
        state.clone(),
        RaceDispatchRequest {
            goal,
            worker_ids: racers.iter().map(|w| w.id.clone()).collect(),
            model_ids: Vec::new(),
            keep_worktree: None,
            related_path: None,
            verify_cmd: plan.verify_cmd.clone(),
            run_adversarial: Some(false),
            wait_for_result: Some(true),
            force_worktree: Some(plan.force_worktree),
        },
    )
    .await;
    let race = match race {
        Ok(r) => r,
        Err(err) => {
            update_subtask(state, &run_id, idx, |st| {
                st.status = OrchestrationSubtaskStatus::Failed;
                st.error = Some(err);
            });
            return false;
        }
    };
    let rank = |status: &str| match status {
        "verified" => 2,
        "done" => 1,
        _ => 0,
    };
    let best = race
        .candidates
        .iter()
        .max_by(|a, b| {
            rank(&a.status)
                .cmp(&rank(&b.status))
                .then(a.composite_score.total_cmp(&b.composite_score))
        })
        .cloned();
    let race_id = race.race_id.clone();
    let candidates = race.candidates.clone();
    let passed = best.as_ref().is_some_and(|b| rank(&b.status) > 0);
    update_subtask(state, &run_id, idx, move |st| {
        st.race_id = Some(race_id.clone());
        for c in &candidates {
            st.attempts.push(OrchestrationAttempt {
                worker_id: c.worker_id.clone(),
                tier: c.tier,
                job_id: c.job_id.clone(),
                race_id: Some(race_id.clone()),
                status: c.status.clone(),
                reason: c.error.clone(),
            });
        }
        if let Some(b) = best {
            st.worker_id = Some(b.worker_id.clone());
            st.tier = Some(b.tier);
            st.job_id = b.job_id.clone();
            st.worktree_path = b.worktree_path.clone();
            st.branch_name = b.branch_name.clone();
            st.verified = b.verified;
            st.diff_stat = Some(b.diff_stat.clone());
            st.summary = b.summary.clone();
            st.error = b.error.clone();
        }
        st.status = if passed {
            if st.verified {
                OrchestrationSubtaskStatus::Verified
            } else {
                OrchestrationSubtaskStatus::Done
            }
        } else {
            OrchestrationSubtaskStatus::Failed
        };
    });
    passed
}

fn light_orient(state: &HubState, goal: &str, focus_paths: &[String]) -> String {
    let root = state.workspace_root();
    let mut lines = vec![format!("Goal: {goal}")];
    for p in focus_paths {
        let exists = state.resolve_path(p).exists();
        lines.push(format!(
            "- focus `{p}`{}",
            if exists { "" } else { " (missing)" }
        ));
    }
    let branch = std::process::Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(&root)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    if let Some(b) = branch {
        lines.push(format!("- git branch: `{b}`"));
        let dirty = std::process::Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(&root)
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).lines().count())
            .unwrap_or(0);
        lines.push(format!("- uncommitted files: {dirty}"));
    } else {
        lines.push("- git: not a repository".to_string());
    }
    lines.join("\n")
}

async fn orient(state: &Arc<HubState>, run: &OrchestrationRun) -> String {
    let librarian_enabled = state
        .config
        .read()
        .expect("config lock poisoned")
        .librarian
        .enabled;
    if librarian_enabled {
        let pkg = crate::librarian::build_briefing(
            state.clone(),
            &run.goal,
            &run.focus_paths,
            Some(1200),
            false,
        )
        .await;
        let mut lines = vec![format!(
            "Brief: {} pointers, {} research docs, {} legacy warnings",
            pkg.pointers.len(),
            pkg.research.len(),
            pkg.legacy_warnings.len()
        )];
        for p in pkg.pointers.iter().take(8) {
            lines.push(format!("- `{}`", p.path));
        }
        for w in pkg.legacy_warnings.iter().take(3) {
            lines.push(format!("- warning: {w}"));
        }
        lines.join("\n")
    } else {
        light_orient(state, &run.goal, &run.focus_paths)
    }
}

fn warn_protected_paths(state: &HubState, run: &OrchestrationRun) {
    for path in run
        .focus_paths
        .iter()
        .chain(run.subtasks.iter().filter_map(|s| s.related_path.as_ref()))
    {
        if let Some(warning) = crate::gatekeeper::protected_path_warning(state, path) {
            add_warning(state, &run.run_id, warning);
        }
    }
}

fn render_agent_handoff(run: &OrchestrationRun) -> String {
    let mut out =
        String::from("# Pineburst Orchestration Hand-off (no Standby worker available)\n");
    out.push_str(&format!(
        "- Goal: {}\n- Playbook: `{}` | mode: `{}`\n",
        run.goal, run.playbook, run.mode
    ));
    if let Some(o) = run.orient_summary.as_deref() {
        out.push_str("\n## Orient\n");
        out.push_str(o);
        out.push('\n');
    }
    out.push_str("\n## Plan (execute these yourself)\n");
    for (i, st) in run.subtasks.iter().enumerate() {
        out.push_str(&format!("{}. {}\n", i + 1, st.task));
    }
    out.push_str("\n## Verify\n");
    if let Some(v) = run.verify_cmd.as_deref() {
        out.push_str(&format!("- Run `{v}`\n"));
    }
    if run.lever_plan.is_empty() {
        out.push_str("- Run `pine_run_lever` with `lever:arch-guard` for a deterministic check\n");
    } else {
        for l in &run.lever_plan {
            out.push_str(&format!("- `pine_run_lever` widget_id=`{l}`\n"));
        }
    }
    out.push_str("\n## Closeout\n- Produce `pine_decision_card`, then post a 3-line summary with `pine_board_post`. Land only after explicit user approval.\n");
    out
}

/// Resolve a lever widget + first button for `run_lever` (built-ins use `run`).
fn lever_button(state: &HubState, lever_id: &str) -> Option<(String, String)> {
    let short = lever_id.strip_prefix("lever:").unwrap_or(lever_id);
    if matches!(short, "doc-lint" | "repo-audit" | "arch-guard") {
        return Some((format!("lever:{short}"), "run".to_string()));
    }
    let cfg = state.config.read().expect("config lock poisoned").clone();
    collect_levers(state, &cfg)
        .into_iter()
        .find(|w| w.widget_id == short || w.widget_id == lever_id)
        .and_then(|w| {
            w.components.iter().find_map(|c| match c {
                BurstComponent::Button { id, .. } => Some((w.widget_id.clone(), id.clone())),
            })
        })
}

async fn run_verify_stage(state: &Arc<HubState>, run_id: &str) -> bool {
    let Some(run) = get_run(state, run_id) else {
        return false;
    };
    let mut results = Vec::new();
    let mut all_passed = true;
    for lever in &run.lever_plan {
        let result = match lever_button(state, lever) {
            None => OrchestrationLeverResult {
                lever_id: lever.clone(),
                passed: false,
                skipped: true,
                summary: "lever not registered".to_string(),
            },
            Some((widget_id, button_id)) => {
                let req = RunLeverRequest {
                    widget_id,
                    button_id,
                    inputs: None,
                    // Never auto-confirm: destructive levers stop with CONFIRMATION_REQUIRED.
                    confirmed: Some(false),
                    skip_board_post: Some(true),
                };
                match crate::worker_pool::run_lever(state.clone(), req).await {
                    Ok(resp) => OrchestrationLeverResult {
                        lever_id: lever.clone(),
                        passed: resp.passed,
                        skipped: false,
                        summary: head_chars(
                            if resp.stdout.trim().is_empty() {
                                &resp.stderr
                            } else {
                                &resp.stdout
                            },
                            400,
                        ),
                    },
                    Err(err) if err.contains("CONFIRMATION_REQUIRED") => OrchestrationLeverResult {
                        lever_id: lever.clone(),
                        passed: false,
                        skipped: true,
                        summary: "destructive lever skipped (needs explicit user confirmation)"
                            .to_string(),
                    },
                    Err(err) => OrchestrationLeverResult {
                        lever_id: lever.clone(),
                        passed: false,
                        skipped: false,
                        summary: err,
                    },
                }
            }
        };
        if result.skipped {
            add_warning(
                state,
                run_id,
                format!("Lever `{}` skipped: {}", result.lever_id, result.summary),
            );
        } else if !result.passed {
            all_passed = false;
        }
        results.push(result);
    }
    update_run(state, run_id, |r| r.lever_results = results);
    all_passed
}

/// Returns true when the adversarial stage raised concerns that need a human.
async fn run_adversarial_stage(state: &Arc<HubState>, plan: &RunPlan) -> bool {
    let run_id = &plan.run_id;
    let adv_cfg = state
        .config
        .read()
        .expect("config lock poisoned")
        .adversarial_gate
        .clone();
    if plan.read_only || !plan.playbook.run_adversarial.unwrap_or(false) {
        return false;
    }
    if !adv_cfg.enabled {
        add_warning(
            state,
            run_id,
            "Adversarial gate disabled in config; skipped",
        );
        return false;
    }
    let Some(run) = get_run(state, run_id) else {
        return false;
    };
    let mut concerns = false;
    for st in &run.subtasks {
        let (Some(wt), Some(builder)) = (st.worktree_path.clone(), st.worker_id.clone()) else {
            continue;
        };
        let diff_lines = st.diff_stat.as_ref().map(|d| d.total_lines).unwrap_or(0);
        if diff_lines < adv_cfg.min_diff_lines_to_trigger {
            continue;
        }
        let builder_family = state
            .workers
            .get(&builder)
            .map(|w| worker_family(w.value()))
            .unwrap_or_else(|| "unknown".to_string());
        if let Err(err) =
            crate::worker_pool::select_breaker_worker(state, &builder, &builder_family, None)
        {
            add_warning(state, run_id, format!("Adversarial skipped: {err}"));
            continue;
        }
        set_phase(
            state,
            run_id,
            OrchestrationPhase::Adversarial,
            Some(format!("breaking {builder}'s diff")),
        );
        match crate::worker_pool::run_adversarial_gate(
            state.clone(),
            AdversarialVerifyRequest {
                worktree_path: wt,
                builder_worker_id: Some(builder),
                breaker_worker_id: None,
                job_id: st.job_id.clone(),
                max_rounds: Some(adv_cfg.max_adversarial_rounds.max(1)),
                force: Some(false),
            },
        )
        .await
        {
            Ok(result) => {
                if result.status == "attack_found" || !result.survived && result.status != "skipped"
                {
                    concerns = true;
                    add_warning(
                        state,
                        run_id,
                        format!("Breaker found issues: {}", head_chars(&result.summary, 200)),
                    );
                }
                update_run(state, run_id, |r| r.adversarial_result = Some(result));
            }
            Err(err) => add_warning(state, run_id, format!("Adversarial gate error: {err}")),
        }
    }
    concerns
}

async fn run_decision_stage(state: &Arc<HubState>, run_id: &str) {
    set_phase(state, run_id, OrchestrationPhase::Decision, None);
    let Some(run) = get_run(state, run_id) else {
        return;
    };
    let primary = run
        .subtasks
        .iter()
        .find(|s| s.worktree_path.is_some())
        .or_else(|| run.subtasks.iter().find(|s| s.job_id.is_some()))
        .cloned();
    let Some(primary) = primary else {
        return;
    };
    let decision = crate::decision::build_decision_summary(
        state,
        &DecisionCardRequest {
            worktree_path: primary.worktree_path.clone(),
            job_id: primary.job_id.clone(),
            worker_id: primary.worker_id.clone(),
        },
    );
    match decision {
        Ok(d) => {
            update_run(state, run_id, |r| r.decision_summary = Some(d));
        }
        Err(err) => add_warning(
            state,
            run_id,
            format!("Decision summary unavailable: {err}"),
        ),
    }
    if let Some(wt) = primary.worktree_path.clone() {
        match crate::worktree::preflight_worktree(
            state.clone(),
            WorktreePreflightRequest {
                worktree_path: wt,
                worker_id: primary.worker_id.clone(),
                job_id: primary.job_id.clone(),
            },
        )
        .await
        {
            Ok(pf) => {
                let value = serde_json::to_value(&pf).ok();
                update_run(state, run_id, |r| r.preflight = value);
            }
            Err(err) => add_warning(state, run_id, format!("Preflight: {err}")),
        }
    }
}

fn phase_emoji(phase: OrchestrationPhase) -> &'static str {
    match phase {
        OrchestrationPhase::ReadyToLand => "✅",
        OrchestrationPhase::AwaitingApproval => "⏸",
        OrchestrationPhase::Failed => "❌",
        OrchestrationPhase::Cancelled => "⏹",
        _ => "▶",
    }
}

fn post_run_summary(state: &HubState, run_id: &str) {
    let Some(run) = get_run(state, run_id) else {
        return;
    };
    let passed = run
        .subtasks
        .iter()
        .filter(|s| {
            matches!(
                s.status,
                OrchestrationSubtaskStatus::Verified | OrchestrationSubtaskStatus::Done
            )
        })
        .count();
    let line1 = format!(
        "{} Orchestration `{}` → {} ({})",
        phase_emoji(run.phase),
        run.playbook,
        run.phase.as_str(),
        head_chars(&run.goal, 80)
    );
    let line2 = format!(
        "Subtasks {passed}/{} passed · mode={} · levers {}/{} · adversarial={}",
        run.subtasks.len(),
        run.mode,
        run.lever_results.iter().filter(|l| l.passed).count(),
        run.lever_results.len(),
        run.adversarial_result
            .as_ref()
            .map(|a| a.status.as_str())
            .unwrap_or("skipped"),
    );
    let line3 = match run.phase {
        OrchestrationPhase::ReadyToLand => {
            "Next: review the Decision card, then approve & land explicitly (nothing was landed automatically).".to_string()
        }
        OrchestrationPhase::AwaitingApproval => format!(
            "Needs your call: {}",
            run.warnings.last().cloned().unwrap_or_else(|| "review and approve, retry, or escalate".to_string())
        ),
        OrchestrationPhase::Failed => format!(
            "Failed: {}",
            run.error.clone().unwrap_or_else(|| "see subtasks".to_string())
        ),
        _ => "Cancelled; workers stopped.".to_string(),
    };
    let related = run.focus_paths.first().cloned();
    let msg = state.post_board_message_with_meta(
        "orchestrator",
        None,
        format!("{line1}\n{line2}\n{line3}"),
        related,
        Some(json!({
            "kind": "orchestration_run",
            "run_id": run.run_id,
            "phase": run.phase,
            "decision_summary": run.decision_summary,
        })),
    );
    update_run(state, run_id, |r| r.board_message_id = Some(msg.id));
}

/// Stop the pipeline at `phase`, stop workers, and post the board summary.
fn finish_run(state: &HubState, run_id: &str, phase: OrchestrationPhase, note: Option<String>) {
    if phase == OrchestrationPhase::Failed {
        if let Some(n) = note.clone() {
            update_run(state, run_id, |r| {
                if r.error.is_none() {
                    r.error = Some(n);
                }
            });
        }
    }
    let applied = set_phase(state, run_id, phase, note);
    if applied {
        post_run_summary(state, run_id);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DriveMode {
    Fresh,
    Retry,
    Escalate,
}

/// The pipeline body. Runs inside its own task so panics are caught by the caller.
async fn drive_pipeline(
    state: Arc<HubState>,
    run_id: String,
    drive: DriveMode,
    note: Option<String>,
) {
    let Some(run) = get_run(&state, &run_id) else {
        return;
    };

    if drive == DriveMode::Fresh {
        // --- Orient ---
        set_phase(&state, &run_id, OrchestrationPhase::Orient, None);
        let summary = orient(&state, &run).await;
        update_run(&state, &run_id, |r| r.orient_summary = Some(summary));
        if is_cancelled(&state, &run_id) {
            return;
        }

        // --- Plan ---
        set_phase(&state, &run_id, OrchestrationPhase::Plan, None);
        let cfg = state.config.read().expect("config lock poisoned").clone();
        let plan = build_plan(&cfg, &run);
        *state
            .active_playbook
            .write()
            .expect("active_playbook lock poisoned") = Some(plan.playbook_name.clone());

        let mut lever_plan = plan.playbook.required_levers.clone();
        lever_plan.dedup();
        update_run(&state, &run_id, |r| r.lever_plan = lever_plan);

        if cfg.git.auto_branch && !plan.read_only {
            match crate::worktree::ensure_feature_branch(
                &state.workspace_root(),
                &cfg.git,
                None,
                Some(&run.goal),
            ) {
                Ok(res) => {
                    let branch = res.branch.clone();
                    update_run(&state, &run_id, |r| r.branch = Some(branch));
                }
                Err(err) => add_warning(&state, &run_id, format!("Auto-branch skipped: {err}")),
            }
        }

        // Small pools: 0 workers -> hand the plan back to the calling agent.
        let workers = eligible_workers(&state);
        if workers.is_empty() {
            add_warning(
                &state,
                &run_id,
                "No Standby worker available; returning the plan to the calling agent",
            );
            if let Some(r) = get_run(&state, &run_id) {
                let handoff = render_agent_handoff(&r);
                update_run(&state, &run_id, |r| r.agent_handoff = Some(handoff));
            }
            finish_run(
                &state,
                &run_id,
                OrchestrationPhase::AwaitingApproval,
                Some("no workers: agent hand-off".to_string()),
            );
            return;
        }
        if run.mode == ExecutionMode::Race && pick_race_workers(&state, false).len() < 2 {
            add_warning(
                &state,
                &run_id,
                "Race needs at least 2 workers; downgraded to single",
            );
            update_run(&state, &run_id, |r| r.mode = ExecutionMode::Single);
        }
    }

    let Some(run) = get_run(&state, &run_id) else {
        return;
    };
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let plan = Arc::new(build_plan(&cfg, &run));

    // --- Execute ---
    warn_protected_paths(&state, &run);
    set_phase(&state, &run_id, OrchestrationPhase::Execute, note);

    let targets: Vec<usize> = match drive {
        DriveMode::Fresh => (0..run.subtasks.len()).collect(),
        DriveMode::Retry | DriveMode::Escalate => {
            let failed: Vec<usize> = run
                .subtasks
                .iter()
                .enumerate()
                .filter(|(_, s)| {
                    !matches!(
                        s.status,
                        OrchestrationSubtaskStatus::Verified | OrchestrationSubtaskStatus::Done
                    )
                })
                .map(|(i, _)| i)
                .collect();
            if failed.is_empty() && drive == DriveMode::Escalate {
                (0..run.subtasks.len()).collect()
            } else {
                failed
            }
        }
    };
    let escalation_log = |st: &OrchestrationSubtask| -> String {
        let mut parts = Vec::new();
        if let Some(e) = st.error.as_deref() {
            parts.push(e.to_string());
        }
        for l in run.lever_results.iter().filter(|l| !l.passed && !l.skipped) {
            parts.push(format!("lever {} failed: {}", l.lever_id, l.summary));
        }
        if let Some(adv) = run.adversarial_result.as_ref() {
            for f in adv.findings.iter().take(5) {
                parts.push(format!("breaker finding: {} — {}", f.title, f.detail));
            }
        }
        if parts.is_empty() {
            "User requested escalation to a stronger tier.".to_string()
        } else {
            parts.join("\n")
        }
    };

    let all_passed = if plan.mode == ExecutionMode::Race && drive == DriveMode::Fresh {
        let mut ok = true;
        for idx in targets {
            let racers = pick_race_workers(&state, false);
            let passed = if racers.len() >= 2 {
                execute_subtask_race(&state, &plan, idx, racers, None).await
            } else {
                execute_subtask(state.clone(), plan.clone(), idx, SubtaskStart::Fresh).await
            };
            let passed = if !passed
                && plan.policy != EscalationPolicy::FailFast
                && !is_cancelled(&state, &run_id)
            {
                let log = get_run(&state, &run_id)
                    .and_then(|r| r.subtasks.get(idx).cloned())
                    .map(|s| escalation_log(&s))
                    .unwrap_or_default();
                set_phase(
                    &state,
                    &run_id,
                    OrchestrationPhase::Escalating,
                    Some(format!("race subtask {} failed", idx + 1)),
                );
                execute_subtask(
                    state.clone(),
                    plan.clone(),
                    idx,
                    SubtaskStart::Escalate { failure_log: log },
                )
                .await
            } else {
                passed
            };
            ok &= passed;
            if !ok && plan.policy == EscalationPolicy::FailFast {
                break;
            }
        }
        ok
    } else {
        let parallel = plan.mode == ExecutionMode::ParallelSubtasks && targets.len() > 1;
        let start_for = |idx: usize| match drive {
            DriveMode::Escalate => SubtaskStart::Escalate {
                failure_log: run
                    .subtasks
                    .get(idx)
                    .map(&escalation_log)
                    .unwrap_or_default(),
            },
            _ => SubtaskStart::Fresh,
        };
        let mut ok = true;
        if parallel {
            let semaphore = Arc::new(tokio::sync::Semaphore::new(plan.max_parallel));
            let mut set = tokio::task::JoinSet::new();
            for idx in targets {
                let start = start_for(idx);
                let st = state.clone();
                let pl = plan.clone();
                let sem = semaphore.clone();
                set.spawn(async move {
                    let Ok(_permit) = sem.acquire_owned().await else {
                        return false;
                    };
                    execute_subtask(st, pl, idx, start).await
                });
            }
            while let Some(res) = set.join_next().await {
                ok &= res.unwrap_or(false);
            }
        } else {
            for idx in targets {
                let passed =
                    execute_subtask(state.clone(), plan.clone(), idx, start_for(idx)).await;
                ok &= passed;
                if !passed
                    && (plan.policy == EscalationPolicy::FailFast || is_cancelled(&state, &run_id))
                {
                    break;
                }
            }
        }
        ok
    };

    if is_cancelled(&state, &run_id) {
        return;
    }
    let Some(after_exec) = get_run(&state, &run_id) else {
        return;
    };
    let all_passed = all_passed
        && after_exec.subtasks.iter().all(|s| {
            matches!(
                s.status,
                OrchestrationSubtaskStatus::Verified | OrchestrationSubtaskStatus::Done
            )
        });
    if !all_passed {
        let failed: Vec<String> = after_exec
            .subtasks
            .iter()
            .enumerate()
            .filter(|(_, s)| s.status == OrchestrationSubtaskStatus::Failed)
            .map(|(i, s)| {
                format!(
                    "#{} {}",
                    i + 1,
                    head_chars(s.error.as_deref().unwrap_or("failed"), 160)
                )
            })
            .collect();
        finish_run(
            &state,
            &run_id,
            if after_exec.subtasks.iter().any(|s| {
                s.consecutive_failures >= cfg.orchestration.thrashing_failure_threshold.max(1)
            }) {
                OrchestrationPhase::AwaitingApproval
            } else {
                OrchestrationPhase::Failed
            },
            Some(format!(
                "Subtasks failed after escalation ({}): {}",
                plan.policy,
                failed.join("; ")
            )),
        );
        return;
    }

    // --- Verify ---
    set_phase(&state, &run_id, OrchestrationPhase::Verify, None);
    let mut needs_approval = false;
    let levers_ok = run_verify_stage(&state, &run_id).await;
    if !levers_ok {
        if plan.policy == EscalationPolicy::FailFast {
            finish_run(
                &state,
                &run_id,
                OrchestrationPhase::Failed,
                Some("Verification lever failed (fail_fast)".to_string()),
            );
            return;
        }
        add_warning(&state, &run_id, "A required verification lever failed");
        needs_approval = true;
    }
    if after_exec
        .subtasks
        .iter()
        .any(|s| s.diff_stat.as_ref().is_some_and(|d| d.blast_radius_warning))
    {
        add_warning(
            &state,
            &run_id,
            "Diff exceeds max_diff_lines (blast radius)",
        );
        needs_approval = true;
    }
    if plan.read_only
        && after_exec
            .subtasks
            .iter()
            .any(|s| !s.changed_files.is_empty())
    {
        add_warning(&state, &run_id, "Read-only playbook but files changed");
        needs_approval = true;
    }
    if is_cancelled(&state, &run_id) {
        return;
    }

    // --- Adversarial ---
    if run_adversarial_stage(&state, &plan).await {
        needs_approval = true;
    }
    if is_cancelled(&state, &run_id) {
        return;
    }

    // --- Decision ---
    run_decision_stage(&state, &run_id).await;
    if is_cancelled(&state, &run_id) {
        return;
    }

    let final_phase = if needs_approval {
        OrchestrationPhase::AwaitingApproval
    } else {
        OrchestrationPhase::ReadyToLand
    };
    finish_run(&state, &run_id, final_phase, None);
}

/// Spawn the pipeline and convert a panic into a Failed run (worker processes retain cancellation guards).
async fn spawn_and_supervise(
    state: Arc<HubState>,
    run_id: String,
    drive: DriveMode,
    note: Option<String>,
) {
    let handle = tokio::spawn(drive_pipeline(state.clone(), run_id.clone(), drive, note));
    if let Err(join_err) = handle.await {
        let reason = if join_err.is_panic() {
            "orchestration pipeline panicked".to_string()
        } else {
            "orchestration pipeline aborted".to_string()
        };
        if !is_cancelled(&state, &run_id) {
            finish_run(&state, &run_id, OrchestrationPhase::Failed, Some(reason));
        }
    }
}

/// Start a Core orchestration run. With `wait_for_result` (default true) this returns once the
/// run reaches a stop phase (AwaitingApproval / ReadyToLand / Failed / Cancelled).
pub async fn run_orchestration(
    state: Arc<HubState>,
    req: OrchestrationRunRequest,
) -> Result<OrchestrationRun, String> {
    let goal = req.goal.trim().to_string();
    if goal.is_empty() {
        return Err("Orchestration goal cannot be empty".to_string());
    }
    let cfg = state.config.read().expect("config lock poisoned").clone();
    if !cfg.orchestration.enabled {
        return Err("Orchestration engine is disabled (orchestration.enabled=false)".to_string());
    }

    let now = Utc::now();
    let run_id = format!("orch-{}", &Uuid::new_v4().simple().to_string()[..12]);
    let subtask_inputs = if req.subtasks.iter().any(|s| !s.task.trim().is_empty()) {
        req.subtasks
            .iter()
            .filter(|s| !s.task.trim().is_empty())
            .cloned()
            .collect()
    } else {
        vec![crate::models::OrchestrationSubtaskInput {
            task: goal.clone(),
            related_path: req.focus_paths.first().cloned(),
        }]
    };
    let subtasks: Vec<OrchestrationSubtask> = subtask_inputs
        .into_iter()
        .enumerate()
        .map(|(i, s)| OrchestrationSubtask {
            consecutive_failures: 0,
            pending_instructions: Vec::new(),
            subtask_id: format!("{run_id}-{}", i + 1),
            task: s.task.trim().to_string(),
            related_path: s
                .related_path
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty()),
            status: OrchestrationSubtaskStatus::Pending,
            worker_id: None,
            tier: None,
            job_id: None,
            race_id: None,
            worktree_path: None,
            branch_name: None,
            verified: false,
            diff_stat: None,
            changed_files: Vec::new(),
            summary: None,
            error: None,
            attempts: Vec::new(),
        })
        .collect();

    let mut run = OrchestrationRun {
        run_id: run_id.clone(),
        goal,
        playbook: String::new(),
        mode: ExecutionMode::Single,
        escalation_policy: cfg.orchestration.default_escalation_policy,
        phase: OrchestrationPhase::Orient,
        history: vec![OrchestrationPhaseRecord {
            phase: OrchestrationPhase::Orient,
            entered_at: now,
            note: None,
        }],
        subtasks,
        focus_paths: req
            .focus_paths
            .iter()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect(),
        verify_cmd: req.verify_cmd.clone().filter(|v| !v.trim().is_empty()),
        acceptance_criteria: req
            .acceptance_criteria
            .clone()
            .filter(|v| !v.trim().is_empty()),
        requested_by: req.requested_by.clone(),
        branch: None,
        orient_summary: None,
        lever_plan: Vec::new(),
        lever_results: Vec::new(),
        adversarial_result: None,
        decision_summary: None,
        preflight: None,
        agent_handoff: None,
        warnings: Vec::new(),
        board_message_id: None,
        error: None,
        approved: false,
        created_at: now,
        updated_at: now,
        finished_at: None,
    };
    let (name, _pb, mode, policy) = resolve_plan(&cfg, &run, req.task_type.as_deref(), req.mode);
    run.playbook = name;
    run.mode = mode;
    run.escalation_policy = policy;

    state.orchestration_runs.insert(run_id.clone(), run.clone());
    state.emit(HubEvent::OrchestrationUpdated(run));

    let wait = req.wait_for_result.unwrap_or(true);
    let fut = spawn_and_supervise(state.clone(), run_id.clone(), DriveMode::Fresh, None);
    if wait {
        fut.await;
    } else {
        tokio::spawn(fut);
    }
    get_run(&state, &run_id).ok_or_else(|| "orchestration run vanished".to_string())
}

/// Escalate one subtask of a stopped run to the next tier (passing failure log + diff),
/// continuing per escalation policy. Does not re-run Verify/Decision.
pub async fn escalate_subtask(
    state: Arc<HubState>,
    run_id: &str,
    subtask_id: &str,
    failure_log: Option<String>,
) -> Result<OrchestrationSubtask, String> {
    let run =
        get_run(&state, run_id).ok_or_else(|| format!("unknown orchestration run: {run_id}"))?;
    if !run.phase.is_stopped() {
        return Err(format!(
            "Run {run_id} is still executing ({})",
            run.phase.as_str()
        ));
    }
    let idx = run
        .subtasks
        .iter()
        .position(|s| s.subtask_id == subtask_id)
        .ok_or_else(|| format!("unknown subtask: {subtask_id}"))?;
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let plan = Arc::new(build_plan(&cfg, &run));
    let log = failure_log
        .or_else(|| run.subtasks[idx].error.clone())
        .unwrap_or_else(|| "User requested escalation".to_string());
    state.orchestration_cancelled.remove(run_id);
    warn_protected_paths(&state, &run);
    set_phase(
        &state,
        run_id,
        OrchestrationPhase::Escalating,
        Some(format!("manual escalation of {subtask_id}")),
    );
    let passed = execute_subtask(
        state.clone(),
        plan,
        idx,
        SubtaskStart::Escalate { failure_log: log },
    )
    .await;
    let next = if passed {
        OrchestrationPhase::AwaitingApproval
    } else {
        OrchestrationPhase::Failed
    };
    finish_run(
        &state,
        run_id,
        next,
        Some(format!("escalation of {subtask_id} finished")),
    );
    get_run(&state, run_id)
        .and_then(|r| r.subtasks.get(idx).cloned())
        .ok_or_else(|| "subtask vanished".to_string())
}

/// User action on a run: approve | retry | escalate | cancel.
/// `approve` never lands: it marks the run approved (AwaitingApproval -> ReadyToLand) and
/// landing stays an explicit, confirmed `pine_worktree_land` / UI action.
pub async fn resume_orchestration(
    state: Arc<HubState>,
    run_id: &str,
    req: OrchestrationActionRequest,
) -> Result<OrchestrationRun, String> {
    let run =
        get_run(&state, run_id).ok_or_else(|| format!("unknown orchestration run: {run_id}"))?;
    let note = req
        .note
        .clone()
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty());
    match req.action {
        OrchestrationAction::Steer => {
            if matches!(run.phase, OrchestrationPhase::Cancelled | OrchestrationPhase::ReadyToLand) { return Err("Run no longer accepts steering".into()); }
            let target = req.target_subtask_id.as_deref().ok_or("target_subtask_id is required")?;
            let instruction = req.instruction.as_deref().map(str::trim).filter(|s| !s.is_empty()).ok_or("instruction is required")?;
            if instruction.len() > 16000 { return Err("instruction is too long".into()); }
            let idx = run.subtasks.iter().position(|s| s.subtask_id == target).ok_or("Unknown subtask")?;
            update_subtask(&state, run_id, idx, |s| { s.pending_instructions.push(instruction.to_string()); s.consecutive_failures = 0; });
            state.post_board_message_with_meta("user",run.subtasks[idx].worker_id.clone(),instruction.to_string(),run.subtasks[idx].related_path.clone(),Some(json!({"kind":"orchestration_steer","run_id":run_id,"target_subtask_id":target,"instruction":instruction,"timestamp":Utc::now()})));
            get_run(&state,run_id).ok_or_else(||"run vanished".into())
        }
        OrchestrationAction::Cancel => {
            if run.phase == OrchestrationPhase::Cancelled {
                return Ok(run);
            }
            state.orchestration_cancelled.insert(run_id.to_string(), ());
            let identity=orchestrator_agent_id(run_id);
            let mut stream_ids=std::collections::HashSet::new();
            for job in state.worker_jobs.iter().filter(|job|job.requested_by.as_deref()==Some(identity.as_str()) && matches!(job.status,crate::models::WorkerJobStatus::Running|crate::models::WorkerJobStatus::Verifying)) {
                stream_ids.extend(job.stream_run_id.clone());
                stream_ids.extend(job.verify_stream_id.clone());
                if let Some(worker)=state.workers.get(&job.worker_id) {stream_ids.extend(worker.last_stream_id.clone());}
            }
            for id in stream_ids {
                if state.streams.get(&id).is_some_and(|s|s.status==StreamStatus::Running) {let _=crate::stream::cancel_stream(state.clone(),&id).await;}
            }
            update_run(&state, run_id, |r| {
                for st in r.subtasks.iter_mut() {
                    if matches!(st.status, OrchestrationSubtaskStatus::Pending | OrchestrationSubtaskStatus::Running) {
                        st.status = OrchestrationSubtaskStatus::Cancelled;
                    }
                }
            });
            finish_run(&state, run_id, OrchestrationPhase::Cancelled, note.or(Some("cancelled by user".to_string())));
            get_run(&state, run_id).ok_or_else(|| "run vanished".to_string())
        }
        OrchestrationAction::Approve => match run.phase {
            OrchestrationPhase::AwaitingApproval | OrchestrationPhase::ReadyToLand => {
                if run.subtasks.iter().any(|s| s.status == OrchestrationSubtaskStatus::Failed) || run.adversarial_result.as_ref().is_some_and(|a|a.findings.iter().any(|f|f.triage==crate::models::FindingTriage::MustFix)) {
                    return Err("Verification is unresolved. Escalate, steer, or cancel before approval.".into());
                }
                update_run(&state, run_id, |r| r.approved = true);
                if run.phase == OrchestrationPhase::AwaitingApproval {
                    set_phase(
                        &state,
                        run_id,
                        OrchestrationPhase::ReadyToLand,
                        Some(note.unwrap_or_else(|| "approved by user".to_string())),
                    );
                }
                let worktrees: Vec<String> = run.subtasks.iter().filter_map(|s| s.worktree_path.clone()).collect();
                state.post_board_message_with_meta(
                    "orchestrator",
                    None,
                    format!(
                        "👍 Run `{}` approved. Land explicitly when ready: {}",
                        run.run_id,
                        if worktrees.is_empty() {
                            "nothing to land".to_string()
                        } else {
                            format!("pine_worktree_land(confirmed: true) for {}", worktrees.join(", "))
                        }
                    ),
                    None,
                    Some(json!({"kind": "orchestration_approved", "run_id": run.run_id, "worktrees": worktrees})),
                );
                get_run(&state, run_id).ok_or_else(|| "run vanished".to_string())
            }
            other => Err(format!(
                "Run {run_id} cannot be approved in phase {} (only awaiting_approval / ready_to_land)",
                other.as_str()
            )),
        },
        OrchestrationAction::Retry | OrchestrationAction::Escalate => {
            if !run.phase.is_stopped() {
                return Err(format!("Run {run_id} is still executing ({})", run.phase.as_str()));
            }
            if run.phase == OrchestrationPhase::Cancelled {
                return Err(format!("Run {run_id} was cancelled; start a new run"));
            }
            state.orchestration_cancelled.remove(run_id);
            update_run(&state, run_id, |r| {
                r.error = None;
                r.approved = false;
                for s in &mut r.subtasks { s.consecutive_failures = 0; }
            });
            let drive = if req.action == OrchestrationAction::Retry {
                DriveMode::Retry
            } else {
                DriveMode::Escalate
            };
            let fut = spawn_and_supervise(state.clone(), run_id.to_string(), drive, note);
            if req.wait_for_result.unwrap_or(true) {
                fut.await;
            } else {
                tokio::spawn(fut);
            }
            get_run(&state, run_id).ok_or_else(|| "run vanished".to_string())
        }
    }
}

/// Markdown block for the active run, embedded in the `pine://orchestration` resource and prompt.
pub fn render_active_run_section(state: &HubState) -> String {
    let mut out = String::from("## Core Orchestration Engine\n");
    out.push_str("- Start non-trivial multi-file work with `pine_orchestrate_run` (goal, task_type?, mode?, subtasks?, focus_paths?, verify_cmd?, acceptance_criteria?). It runs Orient → Plan → Execute → Verify → Escalate → Adversarial → Decision and stops at `ready_to_land` / `awaiting_approval` (it never lands).\n");
    out.push_str("- Check progress with `pine_orchestrate_status`; act with `pine_orchestrate_resume` (action=approve|retry|escalate|cancel). Landing stays an explicit `pine_worktree_land(confirmed: true)` after user approval.\n");
    match active_run(state) {
        Some(run) => {
            let passed = run
                .subtasks
                .iter()
                .filter(|s| {
                    matches!(
                        s.status,
                        OrchestrationSubtaskStatus::Verified | OrchestrationSubtaskStatus::Done
                    )
                })
                .count();
            out.push_str(&format!(
                "- Active run: `{}` phase=`{}` playbook=`{}` mode=`{}` subtasks={}/{} goal=\"{}\"\n",
                run.run_id,
                run.phase.as_str(),
                run.playbook,
                run.mode,
                passed,
                run.subtasks.len(),
                head_chars(&run.goal, 100)
            ));
            for w in run.warnings.iter().take(3) {
                out.push_str(&format!("  - warning: {w}\n"));
            }
        }
        None => out.push_str("- Active run: none\n"),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use uuid::Uuid;

    use crate::models::{
        BurstScope, CanonicalRule, DoNotMimicRule, WorkerConfig, WorkerRunnerConfig,
    };

    fn make_test_state(root: PathBuf, mut cfg: PineburstConfig) -> HubState {
        cfg.worker_pool.default_verify_cmd = Some("cargo test --lib".to_string());
        cfg.worker_pool.workers.push(WorkerConfig {
            id: "coder-fast".to_string(),
            display_name: "Fast Coder".to_string(),
            role: "Implementation".to_string(),
            fruit_icon: None,
            enabled: true,
            auto_worktree: true,
            fallback_worker_id: None,
            tier: Some(WorkerTier::Fast),
            model_family: None,
            verify_cmd: Some("cargo check".to_string()),
            max_verify_retries: 1,
            max_diff_lines: Some(120),
            model_id: None,
            runner: Some(WorkerRunnerConfig::Cli {
                command: "echo".to_string(),
                args: vec!["ok".to_string()],
                cwd: None,
            }),
        });
        cfg.architecture_guard.canonical.push(CanonicalRule {
            topic: "hub".to_string(),
            path: "src/hub.rs".to_string(),
            note: Some("Primary hub".to_string()),
        });
        cfg.architecture_guard.do_not_mimic.push(DoNotMimicRule {
            pattern: "src/legacy/*".to_string(),
            reason: "Deprecated".to_string(),
            prefer_instead: "src/hub.rs".to_string(),
        });
        cfg.orchestration
            .custom_rules
            .push("Always run arch-guard before merge".to_string());
        cfg.orchestration.playbooks.insert(
            "feature".to_string(),
            PlaybookConfig {
                preferred_impl_tier: Some(WorkerTier::Standard),
                preferred_review_worker: Some("reviewer".to_string()),
                require_doc_sync: Some(true),
                prefer_minimal_diff: Some(false),
                ..Default::default()
            },
        );

        let state = HubState::new(root, 0, cfg);
        state.upsert_burst(BurstWidget {
            widget_id: "unit-tests".to_string(),
            scope: BurstScope::Global,
            agent_id: None,
            agent_name: None,
            title: "Unit Tests".to_string(),
            components: vec![BurstComponent::Button {
                id: "run".to_string(),
                label: "Run Tests".to_string(),
                command: "cargo test".to_string(),
                destructive: false,
                variant: None,
                cwd: None,
            }],

            kind: BurstWidgetKind::Lever,
            updated_at: chrono::Utc::now(),
        });
        state
    }

    #[test]
    fn render_skill_includes_protocol_workers_levers_policies_and_custom_rules() {
        let tmp = std::env::temp_dir().join(format!("pineburst-orch-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();

        let state = make_test_state(tmp.clone(), PineburstConfig::default());
        let (content, source, active) = render_orchestration_skill(&state);

        assert_eq!(source, "generated+custom");
        assert!(active.is_none());
        assert!(content.contains(
            "Orient -> Coordinate -> Tiered Delegation -> Verify & Escalate -> Closeout"
        ));
        assert!(content.contains("coder-fast"));
        assert!(content.contains("tier=`fast`"));
        assert!(content.contains("unit-tests"));
        assert!(content.contains("lever:arch-guard"));
        assert!(content.contains("src/legacy/*"));
        assert!(content.contains("Always run arch-guard before merge"));
        assert!(content.contains("`feature`"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn render_orchestrate_prompt_sets_active_playbook_and_loads_external_skill() {
        let tmp = std::env::temp_dir().join(format!("pineburst-orch-ext-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(
            tmp.join("SKILL.md"),
            "# Custom Team Skill\nNever push to main directly.\n",
        )
        .unwrap();

        let mut cfg = PineburstConfig::default();
        cfg.orchestration.external_skill_path = Some("SKILL.md".to_string());
        let state = make_test_state(tmp.clone(), cfg);

        let prompt = render_orchestrate_prompt(&state, Some("feature"), Some("Add librarian"));
        assert_eq!(
            state.active_playbook.read().unwrap().as_deref(),
            Some("feature")
        );
        assert!(prompt.contains("Add librarian"));
        assert!(prompt.contains("Active Playbook**: `feature`"));
        assert!(prompt.contains("Skill Source**: `external`"));
        assert!(prompt.contains("Never push to main directly."));

        let playbooks_md = render_playbooks(&state);
        assert!(playbooks_md.contains("`feature` [ACTIVE]"));

        let hint = render_hint(&state);
        assert_eq!(hint.lines().count(), 5);
        assert!(hint.contains("playbook=feature"));
        assert!(hint.contains("coder-fast:fast:standby"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    // ------------------------------------------------------------------
    // Core Orchestration Engine (v2.1) tests — mock CLI workers only.
    // ------------------------------------------------------------------

    use crate::models::{
        EscalationPolicy, ExecutionMode, OrchestrationAction, OrchestrationActionRequest,
        OrchestrationPhase, OrchestrationRunRequest, OrchestrationSubtaskStatus,
        WorktreeLandStatus,
    };
    use std::sync::Arc;

    fn sh_worker(id: &str, tier: WorkerTier, family: &str, script: &str) -> WorkerConfig {
        WorkerConfig {
            id: id.to_string(),
            display_name: id.to_string(),
            role: "Implementation".to_string(),
            fruit_icon: None,
            enabled: true,
            auto_worktree: false,
            fallback_worker_id: None,
            tier: Some(tier),
            model_family: Some(family.to_string()),
            verify_cmd: None,
            max_verify_retries: 0,
            max_diff_lines: None,
            model_id: None,
            runner: Some(WorkerRunnerConfig::Cli {
                command: "sh".to_string(),
                args: vec![
                    "-c".to_string(),
                    script.to_string(),
                    "sh".to_string(),
                    "{{prompt}}".to_string(),
                ],
                cwd: None,
            }),
        }
    }

    fn engine_state(root: PathBuf, cfg: PineburstConfig) -> Arc<HubState> {
        Arc::new(HubState::new_with_registry_opts(root, 0, cfg, false))
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pineburst-orch-{tag}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn init_git(dir: &std::path::Path) {
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(dir)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {args:?} failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        git(&["init", "-b", "main"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        std::fs::write(dir.join("target.txt"), "initial\n").unwrap();
        git(&["add", "target.txt"]);
        git(&["commit", "-m", "init"]);
    }

    async fn run_with_timeout(
        state: Arc<HubState>,
        req: OrchestrationRunRequest,
    ) -> crate::models::OrchestrationRun {
        tokio::time::timeout(Duration::from_secs(90), run_orchestration(state, req))
            .await
            .expect("orchestration run timed out")
            .expect("orchestration run errored")
    }

    #[test]
    fn builtin_playbooks_merge_under_user_overrides() {
        let mut cfg = PineburstConfig::default();
        assert!(cfg.orchestration.enabled, "Core engine is on by default");
        let pbs = cfg.orchestration.effective_playbooks();
        let feature = &pbs["feature"];
        assert_eq!(feature.preferred_impl_tier, Some(WorkerTier::Standard));
        assert_eq!(feature.force_worktree, Some(true));
        assert_eq!(feature.run_adversarial, Some(true));
        assert_eq!(feature.require_doc_sync, Some(true));
        let bugfix = &pbs["bugfix"];
        assert_eq!(bugfix.preferred_impl_tier, Some(WorkerTier::Fast));
        assert_eq!(bugfix.prefer_minimal_diff, Some(true));
        let refactor = &pbs["refactor"];
        assert_eq!(refactor.preferred_impl_tier, Some(WorkerTier::Heavy));
        assert_eq!(
            refactor.required_levers,
            vec!["lever:arch-guard".to_string()]
        );
        let review = &pbs["review"];
        assert_eq!(review.read_only, Some(true));
        assert_eq!(review.force_worktree, Some(false));
        assert_eq!(review.run_adversarial, Some(false));
        assert_eq!(review.preferred_review_worker.as_deref(), Some("reviewer"));

        cfg.orchestration.playbooks.insert(
            "Feature".to_string(),
            PlaybookConfig {
                preferred_impl_tier: Some(WorkerTier::Heavy),
                ..Default::default()
            },
        );
        let (name, merged) = cfg.orchestration.resolve_playbook("feature").unwrap();
        assert_eq!(name, "Feature");
        assert_eq!(
            merged.preferred_impl_tier,
            Some(WorkerTier::Heavy),
            "user key overrides"
        );
        assert_eq!(merged.force_worktree, Some(true), "built-in fields survive");
        assert_eq!(
            infer_playbook_from_goal("Fix the crash in the parser"),
            Some("bugfix")
        );
        assert_eq!(
            infer_playbook_from_goal("Refactor the hub"),
            Some("refactor")
        );
        assert_eq!(infer_playbook_from_goal("Add a settings page"), None);
    }

    /// (1) Default playbook routing: goal without keywords -> `feature` -> standard tier,
    /// and `worker_id="auto"` honors the active playbook tier.
    #[tokio::test]
    async fn default_playbook_routes_to_standard_and_auto_dispatch_honors_active_playbook() {
        let dir = temp_dir("route");
        init_git(&dir);
        let mut cfg = PineburstConfig::default();
        cfg.worker_pool.workers = vec![
            sh_worker("w-fast", WorkerTier::Fast, "local", "echo fast-done"),
            sh_worker("w-std", WorkerTier::Standard, "local", "echo std-done"),
            sh_worker("w-heavy", WorkerTier::Heavy, "local", "echo heavy-done"),
        ];
        let state = engine_state(dir.clone(), cfg);

        let run = run_with_timeout(
            state.clone(),
            OrchestrationRunRequest {
                goal: "Add a settings page".to_string(),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(run.playbook, "feature");
        assert_eq!(run.mode, ExecutionMode::Single);
        assert_eq!(run.subtasks[0].worker_id.as_deref(), Some("w-std"));
        assert_eq!(run.subtasks[0].tier, Some(WorkerTier::Standard));
        assert_eq!(run.phase, OrchestrationPhase::ReadyToLand);
        let phases: Vec<OrchestrationPhase> = run.history.iter().map(|h| h.phase).collect();
        for p in [
            OrchestrationPhase::Orient,
            OrchestrationPhase::Plan,
            OrchestrationPhase::Execute,
            OrchestrationPhase::Verify,
            OrchestrationPhase::Decision,
        ] {
            assert!(phases.contains(&p), "missing phase {p:?} in {phases:?}");
        }
        assert_eq!(
            state.active_playbook.read().unwrap().as_deref(),
            Some("feature")
        );

        // worker_id="auto" follows the active playbook's preferred tier.
        for (playbook, expected) in [
            ("refactor", "w-heavy"),
            ("bugfix", "w-fast"),
            ("feature", "w-std"),
        ] {
            *state.active_playbook.write().unwrap() = Some(playbook.to_string());
            let resp = crate::worker_pool::dispatch_worker(
                state.clone(),
                crate::models::DispatchWorkerRequest {
                    worker_id: "auto".to_string(),
                    task: "Implement the thing".to_string(),
                    wait_for_result: Some(true),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
            assert_eq!(resp.worker_id, expected, "playbook {playbook}");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// (2) fast -> standard auto-escalation passes the failure log to the next tier.
    #[tokio::test]
    async fn bugfix_escalates_fast_to_standard_with_failure_log() {
        let dir = temp_dir("escalate");
        init_git(&dir);
        let mut cfg = PineburstConfig::default();
        cfg.worker_pool.workers = vec![
            sh_worker(
                "w-fast",
                WorkerTier::Fast,
                "local",
                "echo 'assertion failed: parser_handles_empty' >&2; exit 3",
            ),
            sh_worker(
                "w-std",
                WorkerTier::Standard,
                "local",
                r#"case "$1" in *"[Escalation from w-fast"*parser_handles_empty*) echo fixed ;; *) echo "no escalation context" >&2; exit 4 ;; esac"#,
            ),
        ];
        let state = engine_state(dir.clone(), cfg);

        let run = run_with_timeout(
            state.clone(),
            OrchestrationRunRequest {
                goal: "Fix the crash in the parser".to_string(),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(run.playbook, "bugfix");
        assert_eq!(run.escalation_policy, EscalationPolicy::RetryThenEscalate);
        let st = &run.subtasks[0];
        let tiers: Vec<(String, WorkerTier, String)> = st
            .attempts
            .iter()
            .map(|a| (a.worker_id.clone(), a.tier, a.status.clone()))
            .collect();
        assert_eq!(tiers.len(), 2, "attempts: {tiers:?}");
        assert_eq!(tiers[0].0, "w-fast");
        assert_eq!(tiers[0].2, "failed");
        assert_eq!(tiers[1].0, "w-std");
        assert_eq!(tiers[1].1, WorkerTier::Standard);
        assert_eq!(tiers[1].2, "done");
        assert_eq!(st.status, OrchestrationSubtaskStatus::Done);
        assert!(run
            .history
            .iter()
            .any(|h| h.phase == OrchestrationPhase::Escalating));
        assert_eq!(run.phase, OrchestrationPhase::ReadyToLand);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Failure stops safely; cancellation cannot resurrect a run.
    #[tokio::test]
    async fn failed_and_cancelled_runs_stop_workers() {
        // Failure (fail_fast)
        let dir = temp_dir("lease-fail");
        init_git(&dir);
        let mut cfg = PineburstConfig::default();
        cfg.orchestration.default_escalation_policy = EscalationPolicy::FailFast;
        cfg.worker_pool.workers = vec![sh_worker("w-std", WorkerTier::Standard, "local", "exit 1")];
        let state = engine_state(dir.clone(), cfg);
        let run = run_with_timeout(
            state.clone(),
            OrchestrationRunRequest {
                goal: "Add caching layer".to_string(),
                focus_paths: vec!["src/cache.rs".to_string()],
                ..Default::default()
            },
        )
        .await;
        assert_eq!(run.phase, OrchestrationPhase::Failed);
        assert!(run.error.is_some());
        assert_eq!(
            run.subtasks[0].attempts.len(),
            1,
            "fail_fast must not escalate"
        );
        let _ = std::fs::remove_dir_all(&dir);

        // Cancel while a worker is running
        let dir = temp_dir("lease-cancel");
        init_git(&dir);
        let mut cfg = PineburstConfig::default();
        cfg.worker_pool.workers = vec![sh_worker(
            "w-std",
            WorkerTier::Standard,
            "local",
            "sleep 20; echo late",
        )];
        let state = engine_state(dir.clone(), cfg);
        let started = run_orchestration(
            state.clone(),
            OrchestrationRunRequest {
                goal: "Add caching layer".to_string(),
                focus_paths: vec!["src/cache.rs".to_string()],
                wait_for_result: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let run_id = started.run_id.clone();
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        loop {
            let run = get_run(&state, &run_id).unwrap();
            if run.subtasks[0].status == OrchestrationSubtaskStatus::Running
                && state
                    .workers
                    .get("w-std")
                    .is_some_and(|w| w.active_job_id.is_some())
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "run never started executing"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let cancelled = resume_orchestration(
            state.clone(),
            &run_id,
            OrchestrationActionRequest {
                target_subtask_id: None,
                instruction: None,
                action: OrchestrationAction::Cancel,
                note: None,
                wait_for_result: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(cancelled.phase, OrchestrationPhase::Cancelled);
        let stopped_by = std::time::Instant::now() + Duration::from_secs(3);
        while state
            .workers
            .get("w-std")
            .is_some_and(|w| matches!(w.status, WorkerStatus::Running | WorkerStatus::Verifying))
        {
            assert!(
                std::time::Instant::now() < stopped_by,
                "cancel left the worker process running"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(state.worker_jobs.iter().all(|j| !matches!(
            j.status,
            crate::models::WorkerJobStatus::Running | crate::models::WorkerJobStatus::Verifying
        )));

        // The pipeline must not resurrect a cancelled run once the worker stops.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let after = get_run(&state, &run_id).unwrap();
        assert_eq!(after.phase, OrchestrationPhase::Cancelled);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn cancellation_stops_running_and_queued_verification() {
        for queued in [false, true] {
            let dir = temp_dir("cancel-verification");
            init_git(&dir);
            let mut cfg = PineburstConfig::default();
            cfg.worker_pool.workers = vec![sh_worker(
                "w-std",
                WorkerTier::Standard,
                "local",
                "echo ready",
            )];
            let state = engine_state(dir.clone(), cfg);
            let held_slot = if queued {
                Some(state.build_slots.clone().acquire_owned().await.unwrap())
            } else {
                None
            };
            let run = run_orchestration(
                state.clone(),
                OrchestrationRunRequest {
                    goal: "Add caching layer".into(),
                    focus_paths: vec!["src/cache.rs".into()],
                    verify_cmd: Some("touch verification-started; sleep 20".into()),
                    wait_for_result: Some(false),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            loop {
                let verification = state
                    .worker_jobs
                    .iter()
                    .find(|job| job.verify_stream_id.is_some())
                    .map(|job| job.clone());
                if let Some(job) = verification {
                    let marker =
                        PathBuf::from(job.worktree_path.unwrap()).join("verification-started");
                    if queued || marker.exists() {
                        break;
                    }
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "verification never started"
                );
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            resume_orchestration(
                state.clone(),
                &run.run_id,
                OrchestrationActionRequest {
                    action: OrchestrationAction::Cancel,
                    target_subtask_id: None,
                    instruction: None,
                    note: None,
                    wait_for_result: None,
                },
            )
            .await
            .unwrap();
            let stopped_by = std::time::Instant::now() + Duration::from_secs(3);
            while state.workers.get("w-std").is_some_and(|worker| {
                matches!(
                    worker.status,
                    WorkerStatus::Running | WorkerStatus::Verifying
                )
            }) {
                assert!(
                    std::time::Instant::now() < stopped_by,
                    "cancel left verification running or queued"
                );
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(state
                .streams
                .iter()
                .all(|stream| stream.status != StreamStatus::Running));
            assert_eq!(
                get_run(&state, &run.run_id).unwrap().phase,
                OrchestrationPhase::Cancelled
            );
            drop(held_slot);
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// (4a) 0 workers: the run returns Orient + Plan + lever plan for the calling agent.
    #[tokio::test]
    async fn zero_workers_returns_agent_handoff_instead_of_failing() {
        let dir = temp_dir("zero");
        let state = engine_state(dir.clone(), PineburstConfig::default());
        let run = run_with_timeout(
            state.clone(),
            OrchestrationRunRequest {
                goal: "Refactor the hub router".to_string(),
                verify_cmd: Some("cargo test".to_string()),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(run.playbook, "refactor");
        assert_eq!(run.phase, OrchestrationPhase::AwaitingApproval);
        assert_eq!(run.lever_plan, vec!["lever:arch-guard".to_string()]);
        let handoff = run.agent_handoff.expect("agent hand-off plan");
        assert!(handoff.contains("Refactor the hub router"));
        assert!(handoff.contains("lever:arch-guard"));
        assert!(handoff.contains("cargo test"));
        assert!(run.orient_summary.is_some());
        assert!(run.subtasks.iter().all(|s| s.attempts.is_empty()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// (4b) + (5) One worker: race downgrades to single, adversarial is skipped (no cross-family
    /// breaker), and the run stops at ReadyToLand without landing; approve never lands either.
    #[tokio::test]
    async fn single_worker_race_downgrade_and_ready_to_land_boundary() {
        let dir = temp_dir("boundary");
        init_git(&dir);
        let mut cfg = PineburstConfig::default();
        cfg.worker_pool.workers = vec![sh_worker(
            "w-std",
            WorkerTier::Standard,
            "local",
            "for i in $(seq 1 25); do echo \"line $i\"; done > target.txt; echo wrote",
        )];
        let state = engine_state(dir.clone(), cfg);
        let run = run_with_timeout(
            state.clone(),
            OrchestrationRunRequest {
                goal: "Add a greeting module".to_string(),
                mode: Some(ExecutionMode::Race),
                ..Default::default()
            },
        )
        .await;

        assert_eq!(
            run.mode,
            ExecutionMode::Single,
            "race downgraded with one worker"
        );
        assert!(
            run.warnings
                .iter()
                .any(|w| w.contains("downgraded to single")),
            "{:?}",
            run.warnings
        );
        assert!(
            run.warnings
                .iter()
                .any(|w| w.contains("Adversarial skipped")),
            "{:?}",
            run.warnings
        );
        assert_eq!(
            run.phase,
            OrchestrationPhase::ReadyToLand,
            "warnings: {:?} error: {:?}",
            run.warnings,
            run.error
        );
        assert!(!run.approved);
        assert!(run.decision_summary.is_some());
        assert!(run.board_message_id.is_some());

        let st = &run.subtasks[0];
        let wt = st
            .worktree_path
            .clone()
            .expect("feature playbook forces a worktree");
        assert!(
            std::fs::read_to_string(std::path::Path::new(&wt).join("target.txt"))
                .unwrap()
                .contains("line 25")
        );
        // Nothing landed: the main checkout is untouched and the job is not marked landed.
        assert_eq!(
            std::fs::read_to_string(dir.join("target.txt")).unwrap(),
            "initial\n"
        );
        let job = state
            .worker_jobs
            .get(st.job_id.as_deref().unwrap())
            .unwrap()
            .clone();
        assert_ne!(job.land_status, Some(WorktreeLandStatus::Landed));

        // Approve marks the run approved but still does not land.
        let approved = resume_orchestration(
            state.clone(),
            &run.run_id,
            OrchestrationActionRequest {
                target_subtask_id: None,
                instruction: None,
                action: OrchestrationAction::Approve,
                note: Some("looks good".to_string()),
                wait_for_result: None,
            },
        )
        .await
        .unwrap();
        assert!(approved.approved);
        assert_eq!(approved.phase, OrchestrationPhase::ReadyToLand);
        assert_eq!(
            std::fs::read_to_string(dir.join("target.txt")).unwrap(),
            "initial\n"
        );
        assert!(Path::new(&wt).exists(), "worktree must not be discarded");

        // Approving a run that is not stopped at an approval phase is refused.
        update_run(&state, &run.run_id, |r| {
            r.phase = OrchestrationPhase::Failed
        });
        assert!(resume_orchestration(
            state.clone(),
            &run.run_id,
            OrchestrationActionRequest {
                target_subtask_id: None,
                instruction: None,
                action: OrchestrationAction::Approve,
                note: None,
                wait_for_result: None,
            },
        )
        .await
        .is_err());

        let _ = std::process::Command::new("git")
            .args(["worktree", "remove", "--force", &wt])
            .current_dir(&dir)
            .output();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn thrashing_stops_at_budget_and_cleans_failed_hypothesis() {
        let root = temp_dir("thrashing-rollback");
        init_git(&root);
        let mut cfg = PineburstConfig::default();
        cfg.worker_pool.enabled = true;
        let mut worker=sh_worker("named",WorkerTier::Fast,"test","printf wrong > target.txt; printf noise > failed.tmp; git add target.txt; printf failed-hypothesis");
        worker.max_verify_retries = 10;
        cfg.worker_pool.workers = vec![worker];
        cfg.orchestration.thrashing_failure_threshold = 3;
        cfg.orchestration.playbooks.insert(
            "bugfix".into(),
            PlaybookConfig {
                run_adversarial: Some(false),
                ..Default::default()
            },
        );
        let state = engine_state(root.clone(), cfg);
        let run = run_with_timeout(
            state.clone(),
            OrchestrationRunRequest {
                goal: "fix target".into(),
                task_type: Some("bugfix".into()),
                verify_cmd: Some("grep -q correct target.txt".into()),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(run.phase, OrchestrationPhase::AwaitingApproval);
        assert_eq!(run.subtasks[0].consecutive_failures, 3);
        let wt = Path::new(run.subtasks[0].worktree_path.as_deref().unwrap());
        assert_eq!(
            std::fs::read_to_string(wt.join("target.txt")).unwrap(),
            "initial\n"
        );
        assert!(!wt.join("failed.tmp").exists());
        assert_eq!(
            std::fs::read_to_string(root.join("target.txt")).unwrap(),
            "initial\n"
        );
        assert!(run.warnings.iter().any(|w| w.contains("3 consecutive")));
        let error = resume_orchestration(
            state,
            &run.run_id,
            OrchestrationActionRequest {
                action: OrchestrationAction::Approve,
                note: None,
                wait_for_result: None,
                target_subtask_id: None,
                instruction: None,
            },
        )
        .await
        .unwrap_err();
        assert!(error.contains("Verification is unresolved"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn running_worker_consumes_steering_and_records_timestamp() {
        let root = temp_dir("steer");
        init_git(&root);
        let mut cfg = PineburstConfig::default();
        cfg.worker_pool.enabled = true;
        cfg.worker_pool.workers=vec![sh_worker("named",WorkerTier::Standard,"test","sleep 0.3; case \"$1\" in *STEER_SENTINEL*) printf correct > target.txt;; *) printf initial > target.txt;; esac; printf done")];
        cfg.orchestration.playbooks.insert(
            "feature".into(),
            PlaybookConfig {
                run_adversarial: Some(false),
                ..Default::default()
            },
        );
        let state = engine_state(root.clone(), cfg);
        let started = run_orchestration(
            state.clone(),
            OrchestrationRunRequest {
                goal: "change target".into(),
                verify_cmd: Some("grep -q correct target.txt".into()),
                wait_for_result: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        loop {
            if state
                .workers
                .get("named")
                .is_some_and(|w| w.status == WorkerStatus::Running)
            {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let steered = resume_orchestration(
            state.clone(),
            &started.run_id,
            OrchestrationActionRequest {
                action: OrchestrationAction::Steer,
                target_subtask_id: Some(started.subtasks[0].subtask_id.clone()),
                instruction: Some("STEER_SENTINEL: write correct".into()),
                note: None,
                wait_for_result: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(steered.run_id, started.run_id);
        let finished = loop {
            let run = get_run(&state, &started.run_id).unwrap();
            if run.phase.is_stopped() {
                break run;
            }
            assert!(std::time::Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        assert_eq!(finished.phase, OrchestrationPhase::ReadyToLand);
        let wt = Path::new(finished.subtasks[0].worktree_path.as_deref().unwrap());
        assert_eq!(
            std::fs::read_to_string(wt.join("target.txt")).unwrap(),
            "correct"
        );
        assert!(state
            .board
            .read()
            .unwrap()
            .iter()
            .any(|m| m.metadata.as_ref().is_some_and(|meta| meta["kind"]
                == "orchestration_steer"
                && meta["timestamp"].is_string())));
        let _ = std::fs::remove_dir_all(root);
    }
}

/// Consume user steering at the next worker turn; the timestamped Board entry remains durable.
pub fn take_worker_instructions(state: &HubState, worker_id: &str) -> String {
    let mut messages = Vec::new();
    let ids: Vec<String> = state
        .orchestration_runs
        .iter()
        .filter(|r| {
            !matches!(
                r.phase,
                OrchestrationPhase::Cancelled | OrchestrationPhase::ReadyToLand
            )
        })
        .map(|r| r.run_id.clone())
        .collect();
    for id in ids {
        update_run(state, &id, |r| {
            for st in &mut r.subtasks {
                if st.worker_id.as_deref() == Some(worker_id) {
                    messages.append(&mut st.pending_instructions);
                }
            }
        });
    }
    messages.join("\n")
}

pub fn remaining_failure_budget(state: &HubState, worker_id: &str) -> u32 {
    let threshold = state
        .config
        .read()
        .unwrap()
        .orchestration
        .thrashing_failure_threshold
        .max(1);
    state
        .orchestration_runs
        .iter()
        .filter(|r| !r.phase.is_stopped())
        .flat_map(|r| r.subtasks.clone())
        .find(|s| {
            s.worker_id.as_deref() == Some(worker_id)
                && s.status == OrchestrationSubtaskStatus::Running
        })
        .map(|s| threshold.saturating_sub(s.consecutive_failures).max(1))
        .unwrap_or(threshold)
}

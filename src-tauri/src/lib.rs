pub mod ask;
pub mod branch;
pub mod cli_bridge;
pub mod config;
pub mod gatekeeper;
pub mod hub;
pub mod librarian;
pub mod mcp;
pub mod models;
pub mod orchestration;
pub mod proactive;
pub mod reviews;
pub mod setup;
pub mod state;
pub mod stdio_proxy;
pub mod stream;
pub mod taste_compiler;
pub mod updater;
pub mod watcher;
pub mod worker_pool;
pub mod worktree;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use tauri::{Emitter, Manager};

use crate::models::{
    AgentSession, AgentStatus, AskRequest, BoardMessage, BoardPostRequest,
    BranchGraph, BriefingPackage, BurstWidget, CatalogSnapshot, CodeLocation,
    DispatchWorkerRequest, DispatchWorkerResponse, FilePayload, HubEvent, HubStateSnapshot,
    PineburstConfig, ProactiveStatus, ProactiveTriggerId,
    ProjectRegistrySnapshot, QaEntry, RerunVerifyRequest, ResearchDoc, ResourceLease,
    RunCommandRequest, RunLeverRequest, RunLeverResponse, StreamRun, TidyPlan, TrajectoryEvent,
    WorkerConfig, WorkerJob, WorkerPoolSnapshot, WorkerStatus, WorkerTestResult, WorkerView,
    WorktreeAvailability, WorktreeDiscardRequest, WorktreeLandRequest, WorktreeLandResponse,
    WorktreeLandStatus, WorktreePreflightRequest, WorktreePreflightResponse,
};
use crate::models::{CreateReviewRequest, ResolveReviewRequest, ReviewItem, ReviewQuery};
use crate::state::HubState;

const PULSE_IDLE_TIMEOUT_SECS: i64 = 15;

#[tauri::command]
async fn worktree_availability(
    state: tauri::State<'_, Arc<HubState>>,
    req: WorktreePreflightRequest,
) -> Result<WorktreeAvailability, String> {
    worktree::worktree_availability(state.inner().clone(), req)
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
async fn preflight_worktree(
    state: tauri::State<'_, Arc<HubState>>,
    req: WorktreePreflightRequest,
) -> Result<WorktreePreflightResponse, String> {
    worktree::preflight_worktree(state.inner().clone(), req)
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
async fn land_worktree(
    state: tauri::State<'_, Arc<HubState>>,
    req: WorktreeLandRequest,
) -> Result<WorktreeLandResponse, String> {
    worktree::land_worktree(state.inner().clone(), req)
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
async fn discard_worktree(
    state: tauri::State<'_, Arc<HubState>>,
    req: WorktreeDiscardRequest,
) -> Result<WorktreeLandStatus, String> {
    worktree::discard_worktree(state.inner().clone(), req)
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
fn get_snapshot(state: tauri::State<'_, Arc<HubState>>) -> HubStateSnapshot {
    state.snapshot()
}

#[tauri::command]
fn read_file_payload(
    state: tauri::State<'_, Arc<HubState>>,
    path: String,
    agent_id: Option<String>,
    worktree_path: Option<String>,
) -> Result<FilePayload, String> {
    hub::read_file_payload_scoped(&state, &path, agent_id.as_deref(), worktree_path.as_deref())
}

#[tauri::command]
fn open_location(
    state: tauri::State<'_, Arc<HubState>>,
    path: String,
    start_line: u32,
    end_line: u32,
    title: Option<String>,
    note: Option<String>,
    focus: Option<bool>,
    agent_id: Option<String>,
) -> CodeLocation {
    let aid = agent_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "local".to_string());
    let start = start_line.max(1);
    let end = end_line.max(start);
    state.record_open(
        &aid,
        path,
        start,
        end,
        title,
        note,
        focus.unwrap_or(true),
    )
}

#[tauri::command]
async fn query_branch(
    state: tauri::State<'_, Arc<HubState>>,
    path: String,
    symbol_name: String,
    depth: Option<u32>,
    include_docs: Option<bool>,
) -> Result<BranchGraph, String> {
    let graph = branch::build_branch_graph_with_docs(
        state.inner().clone(),
        path,
        symbol_name,
        depth.unwrap_or(1),
        include_docs.unwrap_or(false),
    )
    .await?;
    state.set_branch(graph.clone());
    Ok(graph)
}

#[tauri::command]
async fn get_semantic_graph(
    state: tauri::State<'_, Arc<HubState>>,
    scope: Option<String>,
    level: Option<crate::models::SemanticLevel>,
    focus: Option<String>,
    include_stale: Option<bool>,
) -> Result<Option<crate::models::SemanticGraph>, String> {
    let query = branch::semantic::SemanticViewQuery {
        scope,
        level,
        focus,
        include_stale,
    };
    branch::semantic::get_view(state.inner(), &query, false)
}

#[tauri::command]
async fn build_semantic_graph(
    state: tauri::State<'_, Arc<HubState>>,
    req: branch::semantic::SemanticBuildRequest,
) -> Result<crate::models::SemanticGraph, String> {
    branch::semantic::build_semantic_graph(state.inner().clone(), req).await
}

#[tauri::command]
async fn expand_semantic_node(
    state: tauri::State<'_, Arc<HubState>>,
    req: branch::semantic::SemanticExpandRequest,
) -> Result<BranchGraph, String> {
    let cfg = state.config.read().expect("config lock poisoned").semantic_graph.clone();
    branch::semantic::ensure_enabled(&cfg)?;
    branch::semantic::expand_semantic_node(state.inner().clone(), req).await
}

#[tauri::command]
async fn save_semantic_labels(
    state: tauri::State<'_, Arc<HubState>>,
    req: branch::semantic::SaveLabelsRequest,
) -> Result<branch::semantic::SaveLabelsResult, String> {
    let cfg = state.config.read().expect("config lock poisoned").semantic_graph.clone();
    branch::semantic::ensure_enabled(&cfg)?;
    branch::semantic::save_external_labels(state.inner(), req)
}

#[tauri::command]
async fn run_burst_command(
    state: tauri::State<'_, Arc<HubState>>,
    req: RunCommandRequest,
) -> Result<StreamRun, String> {
    stream::run_command(state.inner().clone(), req).await
}

#[tauri::command]
async fn run_lever(
    state: tauri::State<'_, Arc<HubState>>,
    req: RunLeverRequest,
) -> Result<RunLeverResponse, String> {
    worker_pool::run_lever(state.inner().clone(), req).await
}

#[tauri::command]
async fn cancel_stream(
    state: tauri::State<'_, Arc<HubState>>,
    run_id: String,
) -> Result<(), String> {
    stream::cancel_stream(state.inner().clone(), &run_id).await
}

#[tauri::command]
fn clear_burst_widget(state: tauri::State<'_, Arc<HubState>>, widget_id: String) -> bool {
    state.clear_burst(&widget_id)
}

#[tauri::command]
fn save_burst_preset(
    state: tauri::State<'_, Arc<HubState>>,
    widget: BurstWidget,
    name: Option<String>,
) -> Result<PineburstConfig, String> {
    config::save_preset(&state, widget, name)
}

#[tauri::command]
fn apply_burst_preset(
    state: tauri::State<'_, Arc<HubState>>,
    preset_id: String,
) -> Result<BurstWidget, String> {
    config::apply_preset(&state, &preset_id)
}

#[tauri::command]
fn delete_burst_preset(
    state: tauri::State<'_, Arc<HubState>>,
    preset_id: String,
) -> Result<PineburstConfig, String> {
    config::delete_preset(&state, &preset_id)
}

#[tauri::command]
fn update_config(
    state: tauri::State<'_, Arc<HubState>>,
    config: PineburstConfig,
) -> Result<PineburstConfig, String> {
    config::update_workspace_config(&state, config)
}

#[tauri::command]
fn get_hooks_config(state: tauri::State<'_, Arc<HubState>>) -> serde_json::Value {
    config::generate_hooks_config(state.hub_port())
}

#[tauri::command]
fn get_board_messages(
    state: tauri::State<'_, Arc<HubState>>,
    since_id: Option<u64>,
    mention_only: Option<bool>,
    agent_id: Option<String>,
) -> Vec<BoardMessage> {
    state.read_board_messages(
        agent_id.as_deref(),
        since_id,
        mention_only.unwrap_or(false),
    )
}

#[tauri::command]
fn post_board_message(
    state: tauri::State<'_, Arc<HubState>>,
    req: BoardPostRequest,
) -> Result<BoardMessage, String> {
    if req.content.trim().is_empty() {
        return Err("Board message content cannot be empty".into());
    }
    let from = req
        .from_agent
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("user");
    let msg = state.post_board_message(from, req.to_agent, req.content, req.related_path);
    worker_pool::dispatch_board_mentions(state.inner().clone(), &msg);
    Ok(msg)
}

#[tauri::command]
fn get_trajectory(
    state: tauri::State<'_, Arc<HubState>>,
    agent_id: Option<String>,
) -> Vec<TrajectoryEvent> {
    state.get_trajectory(agent_id.as_deref())
}

#[tauri::command]
fn list_workers(
    state: tauri::State<'_, Arc<HubState>>,
    include_disabled: Option<bool>,
) -> WorkerPoolSnapshot {
    let mut snap = state.worker_pool_snapshot();
    if include_disabled == Some(false) {
        snap.workers
            .retain(|w| w.enabled && w.status != WorkerStatus::Disabled);
    }
    snap
}

#[tauri::command]
fn register_worker(
    state: tauri::State<'_, Arc<HubState>>,
    config: WorkerConfig,
) -> Result<WorkerView, String> {
    worker_pool::register_worker(&state, config)
}

#[tauri::command]
fn remove_worker(state: tauri::State<'_, Arc<HubState>>, id: String) -> Result<bool, String> {
    worker_pool::remove_worker(&state, &id)
}

#[tauri::command]
fn toggle_worker(
    state: tauri::State<'_, Arc<HubState>>,
    id: Option<String>,
    enabled: bool,
) -> Result<WorkerPoolSnapshot, String> {
    worker_pool::toggle_worker(&state, id.as_deref(), enabled)
}

#[tauri::command]
fn reset_worker(state: tauri::State<'_, Arc<HubState>>, id: String) -> Result<WorkerView, String> {
    worker_pool::reset_worker(&state, &id)
}

#[tauri::command]
async fn test_worker(
    state: tauri::State<'_, Arc<HubState>>,
    id: String,
) -> Result<WorkerTestResult, String> {
    worker_pool::test_worker(&state, &id).await
}

#[tauri::command]
async fn dispatch_worker(
    state: tauri::State<'_, Arc<HubState>>,
    req: DispatchWorkerRequest,
) -> Result<DispatchWorkerResponse, String> {
    worker_pool::dispatch_worker(state.inner().clone(), req).await
}

#[tauri::command]
async fn rerun_worker_verify(
    state: tauri::State<'_, Arc<HubState>>,
    id: String,
    req: Option<RerunVerifyRequest>,
) -> Result<WorkerJob, String> {
    worker_pool::rerun_worker_verify(state.inner().clone(), &id, req.unwrap_or_default()).await
}

#[tauri::command]
fn get_worker_job(
    state: tauri::State<'_, Arc<HubState>>,
    job_id: String,
) -> Result<WorkerJob, String> {
    state
        .worker_jobs
        .get(&job_id)
        .map(|e| e.value().clone())
        .ok_or_else(|| format!("worker job not found: {job_id}"))
}

#[tauri::command]
fn list_qa_history(state: tauri::State<'_, Arc<HubState>>, query: Option<String>) -> Vec<QaEntry> {
    ask::list_qa_history(&state, query.as_deref())
}

#[tauri::command]
async fn ask_question(
    state: tauri::State<'_, Arc<HubState>>,
    req: AskRequest,
) -> Result<QaEntry, String> {
    ask::run_ask(state.inner().clone(), req).await
}

#[tauri::command]
fn pin_qa_entry(
    state: tauri::State<'_, Arc<HubState>>,
    id: String,
    pinned: bool,
) -> Result<QaEntry, String> {
    ask::pin_qa_entry(&state, &id, pinned)
}

#[tauri::command]
fn delete_qa_entry(state: tauri::State<'_, Arc<HubState>>, id: String) -> Result<bool, String> {
    ask::delete_qa_entry(&state, &id)
}

#[tauri::command]
async fn switch_workspace(
    state: tauri::State<'_, Arc<HubState>>,
    workspace_root: String,
) -> Result<HubStateSnapshot, String> {
    hub::hot_swap_workspace(state.inner().clone(), PathBuf::from(&workspace_root)).await
}

#[tauri::command]
fn list_projects(state: tauri::State<'_, Arc<HubState>>) -> ProjectRegistrySnapshot {
    state.project_registry_snapshot()
}

#[tauri::command]
async fn switch_project(
    state: tauri::State<'_, Arc<HubState>>,
    project_id: String,
) -> Result<HubStateSnapshot, String> {
    let root_path = {
        let reg = state
            .project_registry
            .read()
            .expect("project_registry lock poisoned");
        reg.projects
            .iter()
            .find(|p| p.id == project_id && !p.hidden)
            .map(|p| p.root_path.clone())
    }
    .ok_or_else(|| format!("project not found: {project_id}"))?;
    hub::hot_swap_workspace(state.inner().clone(), PathBuf::from(root_path)).await
}

#[tauri::command]
fn pin_project(
    state: tauri::State<'_, Arc<HubState>>,
    id: String,
    pinned: bool,
) -> Result<ProjectRegistrySnapshot, String> {
    state.pin_project(&id, pinned)
}

#[tauri::command]
fn hide_project(
    state: tauri::State<'_, Arc<HubState>>,
    id: String,
    hidden: bool,
) -> Result<ProjectRegistrySnapshot, String> {
    state.hide_project(&id, hidden)
}

#[tauri::command]
async fn get_catalog(
    state: tauri::State<'_, Arc<HubState>>,
    refresh: Option<bool>,
) -> Result<CatalogSnapshot, String> {
    if refresh != Some(true) {
        if let Some(existing) = state.catalog.read().expect("catalog lock poisoned").clone() {
            return Ok(existing);
        }
    }
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || librarian::build_catalog(&st))
        .await
        .map_err(|e| format!("catalog task failed: {e}"))
}

#[tauri::command]
async fn get_briefing(
    state: tauri::State<'_, Arc<HubState>>,
    task: String,
    max_tokens: Option<u32>,
    related_paths: Option<Vec<String>>,
) -> Result<BriefingPackage, String> {
    Ok(librarian::build_briefing(
        state.inner().clone(),
        &task,
        &related_paths.unwrap_or_default(),
        max_tokens,
        false,
    )
    .await)
}

#[tauri::command]
async fn list_research(
    state: tauri::State<'_, Arc<HubState>>,
    include_stale_only: Option<bool>,
) -> Result<Vec<ResearchDoc>, String> {
    let st = state.inner().clone();
    let stale_only = include_stale_only.unwrap_or(false);
    tokio::task::spawn_blocking(move || {
        let mut docs = librarian::list_research_docs(&st, false);
        if stale_only {
            docs.retain(|d| d.is_stale);
        }
        docs
    })
    .await
    .map_err(|e| format!("list research task failed: {e}"))
}

#[tauri::command]
fn list_leases(state: tauri::State<'_, Arc<HubState>>) -> Vec<ResourceLease> {
    gatekeeper::list_resources(&state)
}

#[tauri::command]
fn release_lease(state: tauri::State<'_, Arc<HubState>>, lease_id: String) -> bool {
    gatekeeper::release_resource(&state, Some(&lease_id), None, None) > 0
}

#[tauri::command]
fn approve_tidy_plan(
    state: tauri::State<'_, Arc<HubState>>,
    plan_id: String,
    approved: bool,
) -> Result<TidyPlan, String> {
    librarian::approve_tidy_plan(&state, &plan_id, approved)
}

#[tauri::command]
fn get_proactive_status(state: tauri::State<'_, Arc<HubState>>) -> ProactiveStatus {
    proactive::status(&state)
}

#[tauri::command]
fn toggle_proactive(state: tauri::State<'_, Arc<HubState>>, enabled: bool) -> ProactiveStatus {
    proactive::toggle_proactive(&state, enabled)
}

#[tauri::command]
fn snooze_proactive(state: tauri::State<'_, Arc<HubState>>, minutes: u64) -> ProactiveStatus {
    proactive::snooze_proactive(&state, minutes)
}

#[tauri::command]
fn mute_proactive_trigger(
    state: tauri::State<'_, Arc<HubState>>,
    trigger_id: ProactiveTriggerId,
    muted: bool,
) -> ProactiveStatus {
    proactive::mute_trigger(&state, trigger_id, muted)
}

#[tauri::command]
fn get_orchestration_skill(state: tauri::State<'_, Arc<HubState>>) -> serde_json::Value {
    let (content, source, playbook) = orchestration::render_orchestration_skill(&state);
    serde_json::json!({
        "content": content,
        "source": source,
        "playbook": playbook,
    })
}

#[tauri::command]
fn list_reviews(
    state: tauri::State<'_, Arc<HubState>>,
    query: ReviewQuery,
) -> Result<Vec<ReviewItem>, String> {
    reviews::list(&state, query)
}

#[tauri::command]
fn create_review(
    state: tauri::State<'_, Arc<HubState>>,
    request: CreateReviewRequest,
) -> Result<ReviewItem, String> {
    reviews::create(&state, request)
}

#[tauri::command]
fn resolve_review(
    state: tauri::State<'_, Arc<HubState>>,
    id: String,
    request: ResolveReviewRequest,
) -> Result<ReviewItem, String> {
    reviews::resolve(
        &state,
        &[id],
        request.resolved_by.as_deref().unwrap_or("user"),
        request.resolution_note.as_deref(),
    )
    .map(|mut items| items.remove(0))
}

#[tauri::command]
fn delete_review(state: tauri::State<'_, Arc<HubState>>, id: String) -> Result<bool, String> {
    reviews::delete(&state, &id)
}

#[tauri::command]
async fn get_update_status(
    updater_state: tauri::State<'_, Arc<updater::UpdaterState>>,
) -> Result<updater::UpdateStatusPayload, String> {
    Ok(updater_state.status.lock().await.clone())
}

#[tauri::command]
async fn check_for_updates(
    app: tauri::AppHandle,
    endpoint: Option<String>,
) -> Result<updater::UpdateStatusPayload, String> {
    updater::perform_check(&app, endpoint.as_deref(), false).await
}

#[tauri::command]
async fn install_update(app: tauri::AppHandle, endpoint: Option<String>) -> Result<(), String> {
    updater::perform_install(&app, endpoint.as_deref()).await
}

#[tauri::command]
async fn detect_environment(
    state: tauri::State<'_, Arc<HubState>>,
) -> Result<setup::EnvironmentDetectResult, String> {
    setup::detect_environment(&state.workspace_root()).await
}

#[tauri::command]
fn get_cli_install_status() -> Result<setup::CliInstallStatus, String> {
    setup::get_cli_install_status()
}

#[tauri::command]
fn install_cli_symlink() -> Result<setup::CliInstallStatus, String> {
    setup::install_cli_symlink()
}

#[tauri::command]
fn get_decision_card(
    state: tauri::State<'_, Arc<HubState>>,
    req: crate::models::DecisionCardRequest,
) -> Result<crate::models::DecisionSummary, String> {
    reviews::build_decision_summary(&state, &req)
}

#[tauri::command]
fn list_orchestration_runs(
    state: tauri::State<'_, Arc<HubState>>,
) -> Vec<crate::models::OrchestrationRun> {
    orchestration::list_runs(&state)
}

#[tauri::command]
fn get_orchestration_run(
    state: tauri::State<'_, Arc<HubState>>,
    run_id: String,
) -> Result<crate::models::OrchestrationRun, String> {
    orchestration::get_run(&state, &run_id).ok_or_else(|| format!("unknown orchestration run: {run_id}"))
}

#[tauri::command]
async fn start_orchestration_run(
    state: tauri::State<'_, Arc<HubState>>,
    mut req: crate::models::OrchestrationRunRequest,
) -> Result<crate::models::OrchestrationRun, String> {
    req.wait_for_result = Some(req.wait_for_result.unwrap_or(false));
    if req.requested_by.is_none() {
        req.requested_by = Some("user".to_string());
    }
    orchestration::run_orchestration(state.inner().clone(), req).await
}

#[tauri::command]
async fn orchestration_action(
    state: tauri::State<'_, Arc<HubState>>,
    run_id: String,
    mut req: crate::models::OrchestrationActionRequest,
) -> Result<crate::models::OrchestrationRun, String> {
    req.wait_for_result = Some(req.wait_for_result.unwrap_or(false));
    orchestration::resume_orchestration(state.inner().clone(), &run_id, req).await
}

#[tauri::command]
fn list_races(state: tauri::State<'_, Arc<HubState>>) -> Vec<crate::models::RaceSession> {
    state.list_races()
}

#[tauri::command]
async fn dispatch_race(
    state: tauri::State<'_, Arc<HubState>>,
    req: crate::models::RaceDispatchRequest,
) -> Result<crate::models::RaceSession, String> {
    worker_pool::dispatch_race(state.inner().clone(), req).await
}

#[tauri::command]
async fn select_race_winner(
    state: tauri::State<'_, Arc<HubState>>,
    race_id: String,
    req: crate::models::RaceSelectWinnerRequest,
) -> Result<crate::models::RaceSession, String> {
    worker_pool::select_race_winner(state.inner().clone(), &race_id, req).await
}

#[tauri::command]
async fn run_adversarial_verify(
    state: tauri::State<'_, Arc<HubState>>,
    req: crate::models::AdversarialVerifyRequest,
) -> Result<crate::models::AdversarialGateResult, String> {
    worker_pool::run_adversarial_gate(state.inner().clone(), req).await
}

#[tauri::command]
fn list_taste_rules(state: tauri::State<'_, Arc<HubState>>) -> Vec<crate::models::TasteRule> {
    state.list_taste_rules()
}

#[tauri::command]
fn compile_taste_rules(
    state: tauri::State<'_, Arc<HubState>>,
    min_occurrences: Option<u32>,
) -> Result<crate::models::TasteCompileReport, String> {
    taste_compiler::compile_taste_rules(&state, min_occurrences)
}

#[tauri::command]
fn decide_taste_rule(
    state: tauri::State<'_, Arc<HubState>>,
    id: String,
    req: crate::models::TasteRuleDecisionRequest,
) -> Result<crate::models::TasteRule, String> {
    taste_compiler::decide_taste_rule(&state, &id, req)
}

#[tauri::command]
fn record_taste_signal(
    state: tauri::State<'_, Arc<HubState>>,
    req: crate::models::RecordTasteSignalRequest,
) -> Result<crate::models::TasteSignal, String> {
    taste_compiler::record_signal(&state, req)
}

#[tauri::command]
fn list_speculative_inbox(
    state: tauri::State<'_, Arc<HubState>>,
) -> Vec<crate::models::SpeculativeItem> {
    state.list_speculative_inbox()
}

#[tauri::command]
async fn trigger_speculative(
    state: tauri::State<'_, Arc<HubState>>,
    req: crate::models::TriggerSpeculativeRequest,
) -> Result<Option<crate::models::SpeculativeItem>, String> {
    proactive::trigger_speculative_execution(state.inner().clone(), req).await
}

#[tauri::command]
fn discard_speculative_item(
    state: tauri::State<'_, Arc<HubState>>,
    id: String,
) -> Result<bool, String> {
    proactive::discard_speculative_item(&state, &id)
}

#[tauri::command]
fn get_cost_savings(state: tauri::State<'_, Arc<HubState>>) -> crate::models::CostSavingsReport {
    state.cost_savings_report()
}

fn maybe_post_agent_activity_summary(
    state: &HubState,
    session: &AgentSession,
    now: chrono::DateTime<Utc>,
) {
    let mut seen_paths = std::collections::HashSet::new();
    let mut edited_files = Vec::new();
    let mut last_worktree: Option<String> = session.worktree_path.clone();
    let mut last_branch: Option<String> = session.branch_name.clone();
    {
        let traj = state.trajectory.read().expect("trajectory lock poisoned");
        for ev in traj.iter().rev() {
            if (now - ev.timestamp).num_seconds() > 60 {
                break;
            }
            if ev.agent_id == session.id && ev.kind == crate::models::TrajectoryKind::Edit {
                if last_worktree.is_none() {
                    last_worktree = ev.worktree_path.clone();
                }
                if last_branch.is_none() {
                    last_branch = ev.branch_name.clone();
                }
                if seen_paths.insert(ev.path.clone()) {
                    edited_files.push(ev.path.clone());
                }
            }
        }
    }
    if edited_files.is_empty() {
        return;
    }
    let dedupe_key = format!("agent_activity_summary:{}", session.id);
    if !state.should_auto_post_board(Some(&dedupe_key), 60) {
        return;
    }
    let top3: Vec<&str> = edited_files.iter().take(3).map(String::as_str).collect();
    let extra = edited_files.len().saturating_sub(top3.len());
    let mut summary = format!(
        "Edited {} file(s): {}",
        edited_files.len(),
        top3.join(", ")
    );
    if extra > 0 {
        summary.push_str(&format!(" (+{extra} more)"));
    }
    let related = edited_files.first().cloned();
    state.post_board_message_with_meta(
        &session.id,
        None,
        summary,
        related,
        Some(serde_json::json!({
            "kind": "agent_activity_summary",
            "file_count": edited_files.len(),
            "files": edited_files,
            "worktree_path": last_worktree,
            "branch_name": last_branch,
        })),
    );
}

pub async fn pulse_idle_decay_loop(state: Arc<HubState>) {
    let mut interval = tokio::time::interval(Duration::from_secs(5));
    loop {
        interval.tick().await;
        let now = Utc::now();
        let mut updated: Vec<(AgentStatus, AgentSession)> = Vec::new();
        for mut entry in state.agents.iter_mut() {
            if entry.status != AgentStatus::Idle
                && (now - entry.last_seen).num_seconds() >= PULSE_IDLE_TIMEOUT_SECS
                && !watcher::agent_has_active_worker_job(&state, &entry.id)
            {
                let prev_status = entry.status;
                entry.status = AgentStatus::Idle;
                updated.push((prev_status, entry.clone()));
            }
        }
        for (prev_status, session) in updated {
            if prev_status == AgentStatus::Editing {
                maybe_post_agent_activity_summary(&state, &session, now);
            }
            state.emit(HubEvent::AgentUpdated(session));
        }

        let _ = gatekeeper::reap_expired_leases(&state);
        let _ = proactive::check_post_milestone_on_idle(state.clone()).await;
    }
}

pub async fn run_headless(workspace_root: PathBuf, port: u16) -> Result<(), String> {
    let cfg = config::load_config(&workspace_root);
    let hub_state = Arc::new(HubState::new(workspace_root.clone(), port, cfg));
    let _ = hub_state.register_project_from_path(&workspace_root);

    watcher::spawn_watcher(hub_state.clone());
    tokio::spawn(pulse_idle_decay_loop(hub_state.clone()));

    let wb_state = hub_state.clone();
    tokio::spawn(async move {
        let _ = proactive::check_welcome_back(wb_state).await;
    });

    hub::start_hub_server(hub_state, port).await
}

pub fn run_gui(workspace_root: PathBuf, port: u16) {
    let cfg = config::load_config(&workspace_root);
    let hub_state = Arc::new(HubState::new(workspace_root.clone(), port, cfg));
    let _ = hub_state.register_project_from_path(&workspace_root);

    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(hub_state.clone())
        .setup(move |app| {
            let updater_state = Arc::new(updater::UpdaterState::new(
                app.package_info().version.to_string(),
            ));
            app.manage(updater_state);
            updater::spawn_background_updater(app.handle().clone());

            let state_for_server = hub_state.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(err) = hub::start_hub_server(state_for_server, port).await {
                    tracing::error!("hub server exited: {err}");
                }
            });

            watcher::spawn_watcher(hub_state.clone());
            tauri::async_runtime::spawn(pulse_idle_decay_loop(hub_state.clone()));

            let wb_state = hub_state.clone();
            tauri::async_runtime::spawn(async move {
                let _ = proactive::check_welcome_back(wb_state).await;
            });

            let app_handle = app.handle().clone();
            let mut rx = hub_state.subscribe();
            tauri::async_runtime::spawn(async move {
                while let Ok(event) = rx.recv().await {
                    let _ = app_handle.emit("pineburst:event", event);
                }
            });

            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_title("Pineburst");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            read_file_payload,
            open_location,
            query_branch,
            get_semantic_graph,
            build_semantic_graph,
            expand_semantic_node,
            save_semantic_labels,
            run_burst_command,
            run_lever,
            cancel_stream,
            clear_burst_widget,
            save_burst_preset,
            apply_burst_preset,
            delete_burst_preset,
            update_config,
            get_hooks_config,
            get_board_messages,
            list_reviews,
            create_review,
            resolve_review,
            delete_review,
            post_board_message,
            get_trajectory,
            list_workers,
            register_worker,
            remove_worker,
            toggle_worker,
            reset_worker,
            test_worker,
            dispatch_worker,
            rerun_worker_verify,
            worktree_availability,
            preflight_worktree,
            land_worktree,
            discard_worktree,
            get_worker_job,
            list_qa_history,
            ask_question,
            pin_qa_entry,
            delete_qa_entry,
            switch_workspace,
            list_projects,
            switch_project,
            pin_project,
            hide_project,
            get_catalog,
            get_briefing,
            list_research,
            list_leases,
            release_lease,
            approve_tidy_plan,
            get_proactive_status,
            toggle_proactive,
            snooze_proactive,
            mute_proactive_trigger,
            get_orchestration_skill,
            get_update_status,
            check_for_updates,
            install_update,
            detect_environment,
            get_cli_install_status,
            install_cli_symlink,
            get_decision_card,
            list_races,
            list_orchestration_runs,
            get_orchestration_run,
            start_orchestration_run,
            orchestration_action,
            dispatch_race,
            select_race_winner,
            run_adversarial_verify,
            list_taste_rules,
            compile_taste_rules,
            decide_taste_rule,
            record_taste_signal,
            list_speculative_inbox,
            trigger_speculative,
            discard_speculative_item,
            get_cost_savings,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Pineburst Tauri application");
}

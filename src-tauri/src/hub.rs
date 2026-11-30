use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::{
    extract::{Path as AxumPath, Query, State},
    http::StatusCode,
    response::sse::{Event, KeepAlive, Sse},
    routing::{delete, get, post, put},
    Json, Router,
};
use futures::stream::Stream;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_stream::{StreamExt, wrappers::BroadcastStream};
use tower_http::cors::CorsLayer;

use crate::config::{self, HubDiscoveryInfo};
use crate::mcp::PineburstMcpServer;
use crate::models::{
    AskRequest, AuditReport, BoardMessage, BoardPostRequest, BranchGraph,
    BriefingPackage, BurstPreset, BurstWidget, CatalogSnapshot, ClaimRequest, ClaimResponse,
    CodeLocation, DispatchWorkerRequest, DispatchWorkerResponse, FilePayload, HideProjectRequest,
    HubStateSnapshot, PinProjectRequest, PinQaRequest, PineburstConfig,
    ProactiveStatus, ProactiveTriggerId, ProjectRegistrySnapshot, PulseAction, PulseCursor,
    PulseRequest, QaEntry, RerunVerifyRequest, ResearchDoc, ResourceLease, RunCommandRequest,
    RunLeverRequest, RunLeverResponse, StreamRun, SwitchProjectRequest, SwitchWorkspaceRequest,
    TidyPlan, ToggleWorkerRequest, TrajectoryEvent, WorkerConfig, WorkerJob, WorkerPoolSnapshot,
    WorkerTestResult, WorkerView,
    WorktreeAvailability, WorktreeDiscardRequest, WorktreeLandRequest, WorktreeLandResponse,
    WorktreeLandStatus, WorktreePreflightRequest, WorktreePreflightResponse,
};
use crate::models::{CreateReviewRequest, ResolveReviewRequest, ReviewItem, ReviewQuery};
use crate::setup::{CliInstallStatus, EnvironmentDetectResult};
use crate::state::HubState;
use crate::worktree::{self, LandingError};

pub const DEFAULT_HUB_PORT: u16 = 47831;

#[derive(Deserialize)]
pub struct FileQuery {
    pub path: String,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub worktree_path: Option<String>,
}

#[derive(Deserialize)]
pub struct BoardQuery {
    #[serde(default)]
    pub since_id: Option<u64>,
    #[serde(default)]
    pub mention_only: Option<bool>,
    #[serde(default)]
    pub agent_id: Option<String>,
}

#[derive(Deserialize)]
pub struct WorkersQuery {
    #[serde(default)]
    pub include_disabled: Option<bool>,
}

#[derive(Deserialize)]
pub struct TrajectoryQuery {
    #[serde(default)]
    pub agent_id: Option<String>,
}

#[derive(Deserialize)]
pub struct OpenLocationRequest {
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub focus: Option<bool>,
    #[serde(default)]
    pub agent_id: Option<String>,
}

#[derive(Deserialize)]
pub struct BranchQueryRequest {
    pub path: String,
    pub symbol_name: String,
    #[serde(default)]
    pub depth: Option<u32>,
    #[serde(default)]
    pub include_docs: Option<bool>,
}

#[derive(Deserialize)]
pub struct SavePresetRequest {
    pub widget: BurstWidget,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Deserialize)]
pub struct AskHistoryQuery {
    #[serde(default)]
    pub q: Option<String>,
}

#[derive(Deserialize)]
pub struct CatalogQuery {
    #[serde(default)]
    pub refresh: Option<bool>,
}

#[derive(Deserialize)]
pub struct BriefingHttpRequest {
    pub task: String,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    #[serde(default)]
    pub related_paths: Option<Vec<String>>,
    #[serde(default)]
    pub summarize: Option<bool>,
}

#[derive(Deserialize, Default)]
pub struct LibrarianAuditHttpRequest {
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(Deserialize)]
pub struct LibrarianTidyHttpRequest {
    pub plan_id: String,
    #[serde(default)]
    pub dry_run: Option<bool>,
}

#[derive(Deserialize)]
pub struct ApproveTidyHttpRequest {
    pub approved: bool,
}

#[derive(Deserialize)]
pub struct ResearchQuery {
    #[serde(default)]
    pub stale_only: Option<bool>,
    #[serde(default)]
    pub include_inactive: Option<bool>,
}

#[derive(Deserialize)]
pub struct ReleaseLeaseHttpRequest {
    #[serde(default)]
    pub lease_id: Option<String>,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub resource: Option<String>,
}

#[derive(Deserialize)]
pub struct ToggleProactiveHttpRequest {
    pub enabled: bool,
}

#[derive(Deserialize)]
pub struct SnoozeProactiveHttpRequest {
    pub minutes: u64,
}

#[derive(Deserialize)]
pub struct MuteProactiveHttpRequest {
    pub trigger_id: ProactiveTriggerId,
    pub muted: bool,
}

type ApiError = (StatusCode, Json<Value>);

fn api_error(status: StatusCode, msg: impl Into<String>, requires_confirmation: bool) -> ApiError {
    (
        status,
        Json(json!({
            "error": msg.into(),
            "requires_confirmation": requires_confirmation,
        })),
    )
}

pub fn ensure_file_baseline(state: &HubState, raw_path: &str) {
    let _ = crate::watcher::capture_baseline_if_missing(state, raw_path);
}

pub fn ensure_file_baseline_for_agent(state: &HubState, agent_id: Option<&str>, raw_path: &str) {
    let (_root, norm, worktree_path, _) = state.resolve_path_for_agent(agent_id, None, raw_path);
    if let Some(wt) = worktree_path {
        let _ = crate::watcher::capture_worktree_baseline_if_missing(state, Path::new(&wt), &norm);
    } else {
        let _ = crate::watcher::capture_baseline_if_missing(state, &norm);
    }
}

pub async fn hot_swap_workspace(
    state: Arc<HubState>,
    new_root: PathBuf,
) -> Result<HubStateSnapshot, String> {
    if !new_root.exists() || !new_root.is_dir() {
        return Err(format!(
            "workspace directory does not exist: {}",
            new_root.display()
        ));
    }
    let canon_root = new_root.canonicalize().unwrap_or(new_root);
    let cfg = config::load_config(&canon_root);
    state.switch_workspace(canon_root.clone(), cfg.clone());
    let _ = state.register_project_from_path(&canon_root);

    crate::watcher::restart_watcher(&state);
    crate::worker_pool::sync_workers_from_config(&state);
    config::sync_lever_widgets_from_config(&state, &cfg);

    let cat_state = state.clone();
    let _ = tokio::task::spawn_blocking(move || {
        crate::librarian::build_catalog(&cat_state);
    })
    .await;

    let port = state.hub_port();
    if port != 0 {
        let discovery = HubDiscoveryInfo {
            port,
            pid: std::process::id(),
            workspace: state.workspace_root().to_string_lossy().to_string(),
        };
        let _ = config::write_hub_discovery(&discovery);
    }

    Ok(state.snapshot())
}

pub fn build_router(state: Arc<HubState>) -> Router {
    let session_manager = Arc::new(LocalSessionManager::default());
    let mcp_state = state.clone();
    let mcp_service = StreamableHttpService::new(
        move || Ok(PineburstMcpServer::new(mcp_state.clone(), None)),
        session_manager,
        StreamableHttpServerConfig::default(),
    );

    Router::new()
        .route("/health", get(handle_health))
        .route("/api/health", get(handle_health))
        .route_service("/mcp", mcp_service)
        .route("/pulse", post(handle_pulse))
        .route("/api/pulse", post(handle_pulse))
        .route("/api/snapshot", get(handle_snapshot))
        .route("/api/events", get(handle_events))
        .route("/api/file", get(handle_file))
        .route("/api/open", post(handle_open))
        .route("/api/branch", post(handle_branch))
        .route("/semantic-graph", get(handle_get_semantic_graph))
        .route("/api/semantic-graph", get(handle_get_semantic_graph))
        .route("/semantic-graph/build", post(handle_build_semantic_graph))
        .route("/api/semantic-graph/build", post(handle_build_semantic_graph))
        .route("/semantic-graph/expand", post(handle_expand_semantic_node))
        .route("/api/semantic-graph/expand", post(handle_expand_semantic_node))
        .route("/semantic-graph/labels", post(handle_save_semantic_labels))
        .route("/api/semantic-graph/labels", post(handle_save_semantic_labels))
        .route("/api/board", get(handle_get_board).post(handle_post_board))
        .route(
            "/api/reviews",
            get(handle_list_reviews).post(handle_create_review),
        )
        .route("/api/reviews/{id}/resolve", post(handle_resolve_review))
        .route("/api/reviews/{id}", delete(handle_delete_review))
        .route("/api/trajectory", get(handle_get_trajectory))
        .route("/api/run", post(handle_run))
        .route("/api/levers/run", post(handle_run_lever))
        .route("/api/stream/{run_id}/cancel", post(handle_cancel_stream))
        .route("/api/burst/{widget_id}", delete(handle_delete_burst))
        .route("/api/presets", get(handle_list_presets).post(handle_save_preset))
        .route("/api/presets/{preset_id}/apply", post(handle_apply_preset))
        .route("/api/presets/{preset_id}", delete(handle_delete_preset))
        .route("/api/config", put(handle_update_config))
        .route("/api/hooks/config", get(handle_hooks_config))
        .route(
            "/api/workers",
            get(handle_list_workers).post(handle_register_worker),
        )
        .route("/api/workers/toggle", post(handle_toggle_worker))
        .route("/api/workers/dispatch", post(handle_dispatch_worker))
        .route("/api/workers/{id}", delete(handle_remove_worker))
        .route("/api/workers/{id}/reset", post(handle_reset_worker))
        .route("/api/workers/{id}/test", post(handle_test_worker))
        .route("/api/workers/{id}/verify", post(handle_rerun_worker_verify))
        .route("/api/workers/jobs/{job_id}", get(handle_get_worker_job))
        .route(
            "/api/worktrees/availability",
            post(handle_worktree_availability),
        )
        .route("/api/worktrees/preflight", post(handle_preflight_worktree))
        .route("/api/worktrees/land", post(handle_land_worktree))
        .route("/api/worktrees/discard", post(handle_discard_worktree))
        .route("/api/ask/history", get(handle_ask_history))
        .route("/api/ask", post(handle_ask))
        .route("/api/ask/{id}/pin", post(handle_pin_qa))
        .route("/api/ask/{id}", delete(handle_delete_qa))
        .route("/api/workspace/switch", post(handle_switch_workspace))
        .route("/api/projects", get(handle_list_projects))
        .route("/api/projects/switch", post(handle_switch_project))
        .route("/api/projects/{id}/pin", post(handle_pin_project))
        .route("/api/projects/{id}/hide", post(handle_hide_project))
        .route("/api/catalog", get(handle_get_catalog))
        .route("/api/briefing", post(handle_build_briefing))
        .route("/api/librarian/audit", post(handle_librarian_audit))
        .route("/api/librarian/tidy", post(handle_librarian_tidy))
        .route("/api/tidy/{plan_id}/approve", post(handle_approve_tidy))
        .route("/api/research", get(handle_list_research))
        .route("/api/leases", get(handle_list_leases))
        .route("/api/leases/claim", post(handle_claim_lease))
        .route("/api/leases/release", post(handle_release_lease_body))
        .route("/api/leases/{lease_id}", delete(handle_delete_lease))
        .route("/api/orchestration/skill", get(handle_orchestration_skill))
        .route(
            "/api/orchestration/runs",
            get(handle_list_orchestration_runs).post(handle_start_orchestration_run),
        )
        .route(
            "/api/orchestration/runs/{run_id}",
            get(handle_get_orchestration_run),
        )
        .route(
            "/api/orchestration/runs/{run_id}/action",
            post(handle_orchestration_action),
        )
        .route("/api/proactive/status", get(handle_proactive_status))
        .route("/api/proactive/toggle", post(handle_proactive_toggle))
        .route("/api/proactive/snooze", post(handle_proactive_snooze))
        .route("/api/proactive/mute", post(handle_proactive_mute))
        .route("/api/onboarding/detect", get(handle_onboarding_detect))
        .route("/api/setup/cli-status", get(handle_cli_status))
        .route("/api/setup/install-cli", post(handle_install_cli))
        .route("/api/decision-card", post(handle_decision_card))
        .route("/api/races", get(handle_list_races))
        .route("/api/races/dispatch", post(handle_dispatch_race))
        .route("/api/races/{race_id}/winner", post(handle_select_race_winner))
        .route("/api/adversarial/verify", post(handle_adversarial_verify))
        .route("/api/taste/rules", get(handle_list_taste_rules))
        .route("/api/taste/compile", post(handle_compile_taste_rules))
        .route(
            "/api/taste/rules/{id}/decision",
            post(handle_decide_taste_rule),
        )
        .route("/api/taste/signals", post(handle_record_taste_signal))
        .route("/api/speculative/inbox", get(handle_list_speculative_inbox))
        .route("/api/speculative/trigger", post(handle_trigger_speculative))
        .route(
            "/api/speculative/{id}/discard",
            post(handle_discard_speculative),
        )
        .route("/api/cost-savings", get(handle_cost_savings))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

pub async fn start_hub_server(state: Arc<HubState>, port: u16) -> Result<(), String> {
    let app = build_router(state.clone());

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| format!("failed to bind hub on {addr}: {e}"))?;

    let bound_port = listener
        .local_addr()
        .map(|a| a.port())
        .unwrap_or(port);
    state.set_hub_port(bound_port);

    let discovery = HubDiscoveryInfo {
        port: bound_port,
        pid: std::process::id(),
        workspace: state.workspace_root().to_string_lossy().to_string(),
    };
    if let Err(err) = config::write_hub_discovery(&discovery) {
        tracing::warn!(error = %err, "Failed to write ~/.pineburst/hub.json");
    }

    tracing::info!(
        port = bound_port,
        workspace = %state.workspace_root().display(),
        "Pineburst hub listening on http://127.0.0.1:{bound_port}"
    );

    axum::serve(listener, app)
        .await
        .map_err(|e| format!("hub server error: {e}"))
}

async fn handle_health(State(state): State<Arc<HubState>>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "port": state.hub_port(),
        "workspace": state.workspace_root().to_string_lossy(),
    }))
}

async fn handle_snapshot(State(state): State<Arc<HubState>>) -> Json<HubStateSnapshot> {
    Json(state.snapshot())
}

async fn handle_file(
    State(state): State<Arc<HubState>>,
    Query(query): Query<FileQuery>,
) -> Result<Json<FilePayload>, ApiError> {
    read_file_payload_scoped(
        &state,
        &query.path,
        query.agent_id.as_deref(),
        query.worktree_path.as_deref(),
    )
    .map(Json)
    .map_err(|e| api_error(StatusCode::NOT_FOUND, e, false))
}

pub fn read_file_payload_for_state(state: &HubState, raw_path: &str) -> Result<FilePayload, String> {
    read_file_payload_scoped(state, raw_path, None, None)
}

pub fn read_file_payload_scoped(
    state: &HubState,
    raw_path: &str,
    agent_id: Option<&str>,
    worktree_override: Option<&str>,
) -> Result<FilePayload, String> {
    let (root, norm, worktree_path, branch_name) =
        state.resolve_path_for_agent(agent_id, worktree_override, raw_path);
    let abs = if Path::new(raw_path).is_absolute() {
        PathBuf::from(raw_path)
    } else {
        root.join(raw_path)
    };
    let content = std::fs::read_to_string(&abs)
        .map_err(|e| format!("failed to read {}: {e}", abs.display()))?;

    if let Some(ref wt) = worktree_path {
        let _ = crate::watcher::capture_worktree_baseline_if_missing(state, Path::new(wt), &norm);
        crate::watcher::handle_worktree_file_change(state, Path::new(wt), &abs);
    } else {
        ensure_file_baseline(state, raw_path);
    }

    let language = abs
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("text")
        .to_string();

    let diffs = if let Some(ref wt) = worktree_path {
        state
            .worktree_diffs
            .get(wt)
            .and_then(|m| m.get(&norm).map(|d| d.value().clone()))
            .unwrap_or_else(|| {
                let ws = state.workspace_root();
                let ws_canon = ws.canonicalize().unwrap_or(ws);
                if wt == ws_canon.to_string_lossy().as_ref() {
                    state
                        .diffs
                        .get(&norm)
                        .map(|d| d.value().clone())
                        .unwrap_or_default()
                } else {
                    Vec::new()
                }
            })
    } else {
        state
            .diffs
            .get(&norm)
            .map(|d| d.value().clone())
            .unwrap_or_default()
    };

    let scope_filter = agent_id.is_some() || worktree_override.is_some();
    let notes = state
        .notes
        .get(&norm)
        .map(|n| {
            n.value()
                .iter()
                .filter(|note| {
                    !scope_filter
                        || worktree_path.is_none()
                        || note.worktree_path.is_none()
                        || note.worktree_path.as_deref() == worktree_path.as_deref()
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let pulses = state
        .pulses
        .iter()
        .filter(|p| {
            p.value().path == norm
                && (!scope_filter
                    || worktree_path.is_none()
                    || p.value().worktree_path.is_none()
                    || p.value().worktree_path.as_deref() == worktree_path.as_deref())
        })
        .map(|p| p.value().clone())
        .collect();
    Ok(FilePayload {
        path: norm,
        content,
        language,
        diffs,
        notes,
        pulses,
        worktree_path,
        branch_name,
    })
}

async fn handle_open(
    State(state): State<Arc<HubState>>,
    Json(req): Json<OpenLocationRequest>,
) -> Json<CodeLocation> {
    let aid = req
        .agent_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "local".to_string());
    let start = req.start_line.max(1);
    let end = req.end_line.max(start);
    let loc = state.record_open(
        &aid,
        req.path,
        start,
        end,
        req.title,
        req.note,
        req.focus.unwrap_or(true),
    );
    Json(loc)
}

async fn handle_branch(
    State(state): State<Arc<HubState>>,
    Json(req): Json<BranchQueryRequest>,
) -> Result<Json<BranchGraph>, ApiError> {
    let graph = crate::branch::build_branch_graph_with_docs(
        state.clone(),
        req.path,
        req.symbol_name,
        req.depth.unwrap_or(1),
        req.include_docs.unwrap_or(false),
    )
    .await
    .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))?;

    state.set_branch(graph.clone());
    Ok(Json(graph))
}

fn semantic_error(err: String) -> ApiError {
    let status = if err == crate::branch::semantic::DISABLED_HINT {
        StatusCode::FORBIDDEN
    } else if err.contains("not found") || err.contains("No semantic graph cached") {
        StatusCode::NOT_FOUND
    } else {
        StatusCode::BAD_REQUEST
    };
    api_error(status, err, false)
}

async fn handle_get_semantic_graph(
    State(state): State<Arc<HubState>>,
    Query(query): Query<crate::branch::semantic::SemanticViewQuery>,
) -> Result<Json<crate::models::SemanticGraph>, ApiError> {
    match crate::branch::semantic::get_view(&state, &query, false).map_err(semantic_error)? {
        Some(graph) => Ok(Json(graph)),
        None => Err(api_error(
            StatusCode::NOT_FOUND,
            "No semantic graph cached for this scope. POST /semantic-graph/build first.",
            false,
        )),
    }
}

async fn handle_build_semantic_graph(
    State(state): State<Arc<HubState>>,
    Json(req): Json<crate::branch::semantic::SemanticBuildRequest>,
) -> Result<Json<crate::models::SemanticGraph>, ApiError> {
    crate::branch::semantic::build_semantic_graph(state, req)
        .await
        .map(Json)
        .map_err(semantic_error)
}

async fn handle_expand_semantic_node(
    State(state): State<Arc<HubState>>,
    Json(req): Json<crate::branch::semantic::SemanticExpandRequest>,
) -> Result<Json<BranchGraph>, ApiError> {
    let cfg = state.config.read().expect("config lock poisoned").semantic_graph.clone();
    crate::branch::semantic::ensure_enabled(&cfg).map_err(semantic_error)?;
    crate::branch::semantic::expand_semantic_node(state, req)
        .await
        .map(Json)
        .map_err(semantic_error)
}

async fn handle_save_semantic_labels(
    State(state): State<Arc<HubState>>,
    Json(req): Json<crate::branch::semantic::SaveLabelsRequest>,
) -> Result<Json<crate::branch::semantic::SaveLabelsResult>, ApiError> {
    let cfg = state.config.read().expect("config lock poisoned").semantic_graph.clone();
    crate::branch::semantic::ensure_enabled(&cfg).map_err(semantic_error)?;
    crate::branch::semantic::save_external_labels(&state, req)
        .map(Json)
        .map_err(semantic_error)
}

async fn handle_run(
    State(state): State<Arc<HubState>>,
    Json(req): Json<RunCommandRequest>,
) -> Result<Json<StreamRun>, ApiError> {
    match crate::stream::run_command(state, req).await {
        Ok(run) => Ok(Json(run)),
        Err(err) => {
            let needs_confirm = err.contains("CONFIRMATION_REQUIRED");
            let status = if needs_confirm {
                StatusCode::CONFLICT
            } else {
                StatusCode::BAD_REQUEST
            };
            Err(api_error(status, err, needs_confirm))
        }
    }
}

async fn handle_run_lever(
    State(state): State<Arc<HubState>>,
    Json(req): Json<RunLeverRequest>,
) -> Result<Json<RunLeverResponse>, ApiError> {
    match crate::worker_pool::run_lever(state, req).await {
        Ok(resp) => Ok(Json(resp)),
        Err(err) => {
            let needs_confirm = err.contains("CONFIRMATION_REQUIRED");
            let status = if needs_confirm {
                StatusCode::CONFLICT
            } else {
                StatusCode::BAD_REQUEST
            };
            Err(api_error(status, err, needs_confirm))
        }
    }
}

async fn handle_cancel_stream(
    State(state): State<Arc<HubState>>,
    AxumPath(run_id): AxumPath<String>,
) -> Result<StatusCode, ApiError> {
    crate::stream::cancel_stream(state, &run_id)
        .await
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn handle_delete_burst(
    State(state): State<Arc<HubState>>,
    AxumPath(widget_id): AxumPath<String>,
) -> StatusCode {
    let _ = state.clear_burst(&widget_id);
    StatusCode::NO_CONTENT
}

async fn handle_list_presets(State(state): State<Arc<HubState>>) -> Json<Vec<BurstPreset>> {
    let cfg = state.config.read().expect("config lock poisoned");
    Json(cfg.presets.clone())
}

async fn handle_save_preset(
    State(state): State<Arc<HubState>>,
    Json(req): Json<SavePresetRequest>,
) -> Result<Json<PineburstConfig>, ApiError> {
    config::save_preset(&state, req.widget, req.name)
        .map(Json)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e, false))
}

async fn handle_apply_preset(
    State(state): State<Arc<HubState>>,
    AxumPath(preset_id): AxumPath<String>,
) -> Result<Json<BurstWidget>, ApiError> {
    config::apply_preset(&state, &preset_id)
        .map(Json)
        .map_err(|e| api_error(StatusCode::NOT_FOUND, e, false))
}

async fn handle_delete_preset(
    State(state): State<Arc<HubState>>,
    AxumPath(preset_id): AxumPath<String>,
) -> Result<Json<PineburstConfig>, ApiError> {
    config::delete_preset(&state, &preset_id)
        .map(Json)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e, false))
}

async fn handle_update_config(
    State(state): State<Arc<HubState>>,
    Json(cfg): Json<PineburstConfig>,
) -> Result<Json<PineburstConfig>, ApiError> {
    config::update_workspace_config(&state, cfg)
        .map(Json)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e, false))
}

async fn handle_hooks_config(State(state): State<Arc<HubState>>) -> Json<Value> {
    Json(config::generate_hooks_config(state.hub_port()))
}

async fn handle_pulse(
    State(state): State<Arc<HubState>>,
    Json(req): Json<PulseRequest>,
) -> Json<PulseCursor> {
    let cursor = state.update_pulse(req);
    crate::gatekeeper::check_soft_lock_on_pulse(
        &state,
        &cursor.agent_id,
        &cursor.path,
        cursor.action,
    );
    if cursor.action == PulseAction::Edit {
        let diff_lines = state
            .diffs
            .get(&cursor.path)
            .map(|d| d.value().len() as u32)
            .unwrap_or(1);
        let st = state.clone();
        let path = cursor.path.clone();
        tokio::spawn(async move {
            let _ = crate::proactive::record_edit_and_check_hygiene(st, &path, diff_lines).await;
        });
        crate::worker_pool::maybe_trigger_pulse_auto_breaker(
            state.clone(),
            &cursor.agent_id,
            &cursor.path,
            diff_lines,
        );
    }
    Json(cursor)
}

async fn handle_get_board(
    State(state): State<Arc<HubState>>,
    Query(query): Query<BoardQuery>,
) -> Json<Vec<BoardMessage>> {
    Json(state.read_board_messages(
        query.agent_id.as_deref(),
        query.since_id,
        query.mention_only.unwrap_or(false),
    ))
}

async fn handle_post_board(
    State(state): State<Arc<HubState>>,
    Json(req): Json<BoardPostRequest>,
) -> Result<Json<BoardMessage>, ApiError> {
    if req.content.trim().is_empty() {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Board message content cannot be empty",
            false,
        ));
    }
    let from = req
        .from_agent
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("user");
    let msg = state.post_board_message(from, req.to_agent, req.content, req.related_path);
    crate::worker_pool::dispatch_board_mentions(state, &msg);
    Ok(Json(msg))
}

fn review_api_error(error: String) -> ApiError {
    api_error(StatusCode::BAD_REQUEST, error, false)
}

async fn handle_list_reviews(
    State(state): State<Arc<HubState>>,
    Query(query): Query<ReviewQuery>,
) -> Result<Json<Vec<ReviewItem>>, ApiError> {
    crate::reviews::list(&state, query)
        .map(Json)
        .map_err(review_api_error)
}

async fn handle_create_review(
    State(state): State<Arc<HubState>>,
    Json(request): Json<CreateReviewRequest>,
) -> Result<Json<ReviewItem>, ApiError> {
    crate::reviews::create(&state, request)
        .map(Json)
        .map_err(review_api_error)
}

async fn handle_resolve_review(
    State(state): State<Arc<HubState>>,
    AxumPath(id): AxumPath<String>,
    Json(request): Json<ResolveReviewRequest>,
) -> Result<Json<ReviewItem>, ApiError> {
    crate::reviews::resolve(
        &state,
        &[id],
        request.resolved_by.as_deref().unwrap_or("user"),
        request.resolution_note.as_deref(),
    )
    .map(|mut items| Json(items.remove(0)))
    .map_err(review_api_error)
}

async fn handle_delete_review(
    State(state): State<Arc<HubState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<bool>, ApiError> {
    crate::reviews::delete(&state, &id)
        .map(Json)
        .map_err(review_api_error)
}

async fn handle_list_workers(
    State(state): State<Arc<HubState>>,
    Query(query): Query<WorkersQuery>,
) -> Json<WorkerPoolSnapshot> {
    let mut snap = state.worker_pool_snapshot();
    if query.include_disabled == Some(false) {
        snap.workers
            .retain(|w| w.enabled && w.status != crate::models::WorkerStatus::Disabled);
    }
    Json(snap)
}

async fn handle_register_worker(
    State(state): State<Arc<HubState>>,
    Json(cfg): Json<WorkerConfig>,
) -> Result<Json<WorkerView>, ApiError> {
    crate::worker_pool::register_worker(&state, cfg)
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_remove_worker(
    State(state): State<Arc<HubState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<bool>, ApiError> {
    crate::worker_pool::remove_worker(&state, &id)
        .map(Json)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e, false))
}

async fn handle_toggle_worker(
    State(state): State<Arc<HubState>>,
    Json(req): Json<ToggleWorkerRequest>,
) -> Result<Json<WorkerPoolSnapshot>, ApiError> {
    crate::worker_pool::toggle_worker(&state, req.id.as_deref(), req.enabled)
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_reset_worker(
    State(state): State<Arc<HubState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<WorkerView>, ApiError> {
    crate::worker_pool::reset_worker(&state, &id)
        .map(Json)
        .map_err(|e| api_error(StatusCode::NOT_FOUND, e, false))
}

async fn handle_test_worker(
    State(state): State<Arc<HubState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<WorkerTestResult>, ApiError> {
    crate::worker_pool::test_worker(&state, &id)
        .await
        .map(Json)
        .map_err(|e| api_error(StatusCode::NOT_FOUND, e, false))
}

async fn handle_dispatch_worker(
    State(state): State<Arc<HubState>>,
    Json(req): Json<DispatchWorkerRequest>,
) -> Result<Json<DispatchWorkerResponse>, ApiError> {
    crate::worker_pool::dispatch_worker(state, req)
        .await
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_rerun_worker_verify(
    State(state): State<Arc<HubState>>,
    AxumPath(id): AxumPath<String>,
    body: axum::body::Bytes,
) -> Result<Json<WorkerJob>, ApiError> {
    let req: RerunVerifyRequest = if body.iter().all(|b| b.is_ascii_whitespace()) {
        RerunVerifyRequest::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| api_error(StatusCode::BAD_REQUEST, format!("invalid JSON: {e}"), false))?
    };
    crate::worker_pool::rerun_worker_verify(state, &id, req)
        .await
        .map(Json)
        .map_err(|e| {
            let status = if e.contains("unknown worker") || e.contains("not found") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_REQUEST
            };
            api_error(status, e, false)
        })
}

fn landing_api_error(err: LandingError) -> ApiError {
    let status = match err {
        LandingError::Conflict(_) => StatusCode::CONFLICT,
        LandingError::Invalid(_) => StatusCode::BAD_REQUEST,
    };
    api_error(status, err.to_string(), false)
}

pub(crate) fn authorize_landing_origin(headers: &axum::http::HeaderMap) -> Result<(), ApiError> {
    let Some(origin) = headers.get(axum::http::header::ORIGIN) else {
        return Ok(());
    };
    let local = origin
        .to_str()
        .ok()
        .and_then(|raw| raw.parse::<axum::http::Uri>().ok())
        .is_some_and(|uri| {
            matches!(uri.scheme_str(), Some("http" | "https"))
                && matches!(uri.host(), Some("localhost" | "127.0.0.1" | "[::1]"))
                && uri
                    .authority()
                    .is_some_and(|authority| !authority.as_str().contains('@'))
                && uri.path_and_query().is_none_or(|path| path.as_str() == "/")
        });
    if local {
        Ok(())
    } else {
        Err(api_error(
            StatusCode::FORBIDDEN,
            "Worktree mutations require a local origin",
            false,
        ))
    }
}

async fn handle_worktree_availability(
    State(state): State<Arc<HubState>>,
    Json(req): Json<WorktreePreflightRequest>,
) -> Result<Json<WorktreeAvailability>, ApiError> {
    worktree::worktree_availability(state, req)
        .await
        .map(Json)
        .map_err(landing_api_error)
}

async fn handle_preflight_worktree(
    State(state): State<Arc<HubState>>,
    Json(req): Json<WorktreePreflightRequest>,
) -> Result<Json<WorktreePreflightResponse>, ApiError> {
    worktree::preflight_worktree(state, req)
        .await
        .map(Json)
        .map_err(landing_api_error)
}

async fn handle_land_worktree(
    State(state): State<Arc<HubState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<WorktreeLandRequest>,
) -> Result<Json<WorktreeLandResponse>, ApiError> {
    authorize_landing_origin(&headers)?;
    worktree::land_worktree(state, req)
        .await
        .map(Json)
        .map_err(landing_api_error)
}

async fn handle_discard_worktree(
    State(state): State<Arc<HubState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<WorktreeDiscardRequest>,
) -> Result<Json<WorktreeLandStatus>, ApiError> {
    authorize_landing_origin(&headers)?;
    worktree::discard_worktree(state, req)
        .await
        .map(Json)
        .map_err(landing_api_error)
}

async fn handle_get_worker_job(
    State(state): State<Arc<HubState>>,
    AxumPath(job_id): AxumPath<String>,
) -> Result<Json<WorkerJob>, ApiError> {
    state
        .worker_jobs
        .get(&job_id)
        .map(|e| Json(e.value().clone()))
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, format!("worker job not found: {job_id}"), false))
}

async fn handle_get_trajectory(
    State(state): State<Arc<HubState>>,
    Query(query): Query<TrajectoryQuery>,
) -> Json<Vec<TrajectoryEvent>> {
    Json(state.get_trajectory(query.agent_id.as_deref()))
}

async fn handle_ask_history(
    State(state): State<Arc<HubState>>,
    Query(query): Query<AskHistoryQuery>,
) -> Json<Vec<QaEntry>> {
    Json(crate::ask::list_qa_history(&state, query.q.as_deref()))
}

async fn handle_ask(
    State(state): State<Arc<HubState>>,
    Json(req): Json<AskRequest>,
) -> Result<Json<QaEntry>, ApiError> {
    crate::ask::run_ask(state, req)
        .await
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_pin_qa(
    State(state): State<Arc<HubState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<PinQaRequest>,
) -> Result<Json<QaEntry>, ApiError> {
    crate::ask::pin_qa_entry(&state, &id, req.pinned)
        .map(Json)
        .map_err(|e| api_error(StatusCode::NOT_FOUND, e, false))
}

async fn handle_delete_qa(
    State(state): State<Arc<HubState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<bool>, ApiError> {
    crate::ask::delete_qa_entry(&state, &id)
        .map(Json)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e, false))
}

async fn handle_switch_workspace(
    State(state): State<Arc<HubState>>,
    Json(req): Json<SwitchWorkspaceRequest>,
) -> Result<Json<HubStateSnapshot>, ApiError> {
    hot_swap_workspace(state, PathBuf::from(&req.workspace_root))
        .await
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_list_projects(State(state): State<Arc<HubState>>) -> Json<ProjectRegistrySnapshot> {
    Json(state.project_registry_snapshot())
}

async fn handle_switch_project(
    State(state): State<Arc<HubState>>,
    Json(req): Json<SwitchProjectRequest>,
) -> Result<Json<HubStateSnapshot>, ApiError> {
    let root_path = {
        let reg = state
            .project_registry
            .read()
            .expect("project_registry lock poisoned");
        reg.projects
            .iter()
            .find(|p| p.id == req.project_id && !p.hidden)
            .map(|p| p.root_path.clone())
    }
    .ok_or_else(|| {
        api_error(
            StatusCode::NOT_FOUND,
            format!("project not found: {}", req.project_id),
            false,
        )
    })?;

    hot_swap_workspace(state, PathBuf::from(root_path))
        .await
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_pin_project(
    State(state): State<Arc<HubState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<PinProjectRequest>,
) -> Result<Json<ProjectRegistrySnapshot>, ApiError> {
    state
        .pin_project(&id, req.pinned)
        .map(Json)
        .map_err(|e| api_error(StatusCode::NOT_FOUND, e, false))
}

async fn handle_hide_project(
    State(state): State<Arc<HubState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<HideProjectRequest>,
) -> Result<Json<ProjectRegistrySnapshot>, ApiError> {
    state
        .hide_project(&id, req.hidden)
        .map(Json)
        .map_err(|e| api_error(StatusCode::NOT_FOUND, e, false))
}

async fn handle_get_catalog(
    State(state): State<Arc<HubState>>,
    Query(query): Query<CatalogQuery>,
) -> Result<Json<CatalogSnapshot>, ApiError> {
    if query.refresh != Some(true) {
        if let Some(existing) = state.catalog.read().expect("catalog lock poisoned").clone() {
            return Ok(Json(existing));
        }
    }
    let st = state.clone();
    let snap = tokio::task::spawn_blocking(move || crate::librarian::build_catalog(&st))
        .await
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("catalog task failed: {e}"), false))?;
    Ok(Json(snap))
}

async fn handle_build_briefing(
    State(state): State<Arc<HubState>>,
    Json(req): Json<BriefingHttpRequest>,
) -> Json<BriefingPackage> {
    let pkg = crate::librarian::build_briefing(
        state,
        &req.task,
        &req.related_paths.unwrap_or_default(),
        req.max_tokens,
        req.summarize.unwrap_or(false),
    )
    .await;
    Json(pkg)
}

async fn handle_librarian_audit(
    State(state): State<Arc<HubState>>,
    body: axum::body::Bytes,
) -> Result<Json<AuditReport>, ApiError> {
    let req: LibrarianAuditHttpRequest = if body.iter().all(|b| b.is_ascii_whitespace()) {
        LibrarianAuditHttpRequest::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| api_error(StatusCode::BAD_REQUEST, format!("invalid JSON: {e}"), false))?
    };
    let st = state.clone();
    let report = tokio::task::spawn_blocking(move || {
        let scope = req.scope.as_deref().map(|s| {
            if s.eq_ignore_ascii_case("folders") {
                "tidy"
            } else {
                s
            }
        });
        crate::librarian::audit_project(&st, req.target.as_deref(), scope)
    })
    .await
    .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("audit task failed: {e}"), false))?;
    Ok(Json(report))
}

async fn handle_librarian_tidy(
    State(state): State<Arc<HubState>>,
    Json(req): Json<LibrarianTidyHttpRequest>,
) -> Result<Json<TidyPlan>, ApiError> {
    let st = state.clone();
    let dry_run = req.dry_run.unwrap_or(false);
    let plan_id = req.plan_id;
    let res = tokio::task::spawn_blocking(move || {
        crate::librarian::execute_tidy_plan(&st, &plan_id, dry_run)
    })
    .await
    .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("tidy task failed: {e}"), false))?;
    res.map(Json).map_err(|e| {
        let needs_approval = e.contains("APPROVAL_REQUIRED");
        let status = if needs_approval {
            StatusCode::CONFLICT
        } else {
            StatusCode::BAD_REQUEST
        };
        api_error(status, e, needs_approval)
    })
}

async fn handle_approve_tidy(
    State(state): State<Arc<HubState>>,
    AxumPath(plan_id): AxumPath<String>,
    Json(req): Json<ApproveTidyHttpRequest>,
) -> Result<Json<TidyPlan>, ApiError> {
    crate::librarian::approve_tidy_plan(&state, &plan_id, req.approved)
        .map(Json)
        .map_err(|e| api_error(StatusCode::NOT_FOUND, e, false))
}

async fn handle_list_research(
    State(state): State<Arc<HubState>>,
    Query(query): Query<ResearchQuery>,
) -> Json<Vec<ResearchDoc>> {
    let mut docs =
        crate::librarian::list_research_docs(&state, query.include_inactive.unwrap_or(false));
    if query.stale_only == Some(true) {
        docs.retain(|d| d.is_stale);
    }
    Json(docs)
}

async fn handle_list_leases(State(state): State<Arc<HubState>>) -> Json<Vec<ResourceLease>> {
    Json(crate::gatekeeper::list_resources(&state))
}

async fn handle_claim_lease(
    State(state): State<Arc<HubState>>,
    Json(req): Json<ClaimRequest>,
) -> Json<ClaimResponse> {
    Json(crate::gatekeeper::claim_resource(&state, req))
}

async fn handle_release_lease_body(
    State(state): State<Arc<HubState>>,
    Json(req): Json<ReleaseLeaseHttpRequest>,
) -> Json<Value> {
    let released = crate::gatekeeper::release_resource(
        &state,
        req.lease_id.as_deref(),
        req.agent_id.as_deref(),
        req.resource.as_deref(),
    );
    Json(json!({ "released": released }))
}

async fn handle_delete_lease(
    State(state): State<Arc<HubState>>,
    AxumPath(lease_id): AxumPath<String>,
) -> Json<bool> {
    let removed =
        crate::gatekeeper::release_resource(&state, Some(&lease_id), None, None) > 0;
    Json(removed)
}

async fn handle_orchestration_skill(State(state): State<Arc<HubState>>) -> Json<Value> {
    let (content, source, playbook) = crate::orchestration::render_orchestration_skill(&state);
    Json(json!({
        "content": content,
        "source": source,
        "playbook": playbook,
    }))
}

async fn handle_proactive_status(State(state): State<Arc<HubState>>) -> Json<ProactiveStatus> {
    Json(crate::proactive::status(&state))
}

async fn handle_proactive_toggle(
    State(state): State<Arc<HubState>>,
    Json(req): Json<ToggleProactiveHttpRequest>,
) -> Json<ProactiveStatus> {
    Json(crate::proactive::toggle_proactive(&state, req.enabled))
}

async fn handle_proactive_snooze(
    State(state): State<Arc<HubState>>,
    Json(req): Json<SnoozeProactiveHttpRequest>,
) -> Json<ProactiveStatus> {
    Json(crate::proactive::snooze_proactive(&state, req.minutes))
}

async fn handle_proactive_mute(
    State(state): State<Arc<HubState>>,
    Json(req): Json<MuteProactiveHttpRequest>,
) -> Json<ProactiveStatus> {
    Json(crate::proactive::mute_trigger(&state, req.trigger_id, req.muted))
}

async fn handle_onboarding_detect(
    State(state): State<Arc<HubState>>,
) -> Result<Json<EnvironmentDetectResult>, ApiError> {
    crate::setup::detect_environment(&state.workspace_root())
        .await
        .map(Json)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e, false))
}

async fn handle_cli_status() -> Result<Json<CliInstallStatus>, ApiError> {
    crate::setup::get_cli_install_status()
        .map(Json)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e, false))
}

async fn handle_install_cli() -> Result<Json<CliInstallStatus>, ApiError> {
    crate::setup::install_cli_symlink()
        .map(Json)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e, false))
}

#[derive(Debug, Deserialize, Default)]
struct CompileTasteHttpRequest {
    #[serde(default)]
    min_occurrences: Option<u32>,
}

async fn handle_decision_card(
    State(state): State<Arc<HubState>>,
    Json(req): Json<crate::models::DecisionCardRequest>,
) -> Result<Json<crate::models::DecisionSummary>, ApiError> {
    crate::reviews::build_decision_summary(&state, &req)
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_list_orchestration_runs(
    State(state): State<Arc<HubState>>,
) -> Json<Vec<crate::models::OrchestrationRun>> {
    Json(crate::orchestration::list_runs(&state))
}

async fn handle_start_orchestration_run(
    State(state): State<Arc<HubState>>,
    Json(mut req): Json<crate::models::OrchestrationRunRequest>,
) -> Result<Json<crate::models::OrchestrationRun>, ApiError> {
    // REST callers (the UI) default to non-blocking; progress arrives via SSE events.
    req.wait_for_result = Some(req.wait_for_result.unwrap_or(false));
    if req.requested_by.is_none() {
        req.requested_by = Some("user".to_string());
    }
    crate::orchestration::run_orchestration(state, req)
        .await
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_get_orchestration_run(
    State(state): State<Arc<HubState>>,
    AxumPath(run_id): AxumPath<String>,
) -> Result<Json<crate::models::OrchestrationRun>, ApiError> {
    crate::orchestration::get_run(&state, &run_id)
        .map(Json)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, format!("unknown orchestration run: {run_id}"), false))
}

async fn handle_orchestration_action(
    State(state): State<Arc<HubState>>,
    AxumPath(run_id): AxumPath<String>,
    Json(mut req): Json<crate::models::OrchestrationActionRequest>,
) -> Result<Json<crate::models::OrchestrationRun>, ApiError> {
    req.wait_for_result = Some(req.wait_for_result.unwrap_or(false));
    crate::orchestration::resume_orchestration(state, &run_id, req)
        .await
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_list_races(
    State(state): State<Arc<HubState>>,
) -> Json<Vec<crate::models::RaceSession>> {
    Json(state.list_races())
}

async fn handle_dispatch_race(
    State(state): State<Arc<HubState>>,
    Json(req): Json<crate::models::RaceDispatchRequest>,
) -> Result<Json<crate::models::RaceSession>, ApiError> {
    crate::worker_pool::dispatch_race(state, req)
        .await
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_select_race_winner(
    State(state): State<Arc<HubState>>,
    AxumPath(race_id): AxumPath<String>,
    Json(req): Json<crate::models::RaceSelectWinnerRequest>,
) -> Result<Json<crate::models::RaceSession>, ApiError> {
    crate::worker_pool::select_race_winner(state, &race_id, req)
        .await
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_adversarial_verify(
    State(state): State<Arc<HubState>>,
    Json(req): Json<crate::models::AdversarialVerifyRequest>,
) -> Result<Json<crate::models::AdversarialGateResult>, ApiError> {
    crate::worker_pool::run_adversarial_gate(state, req)
        .await
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_list_taste_rules(
    State(state): State<Arc<HubState>>,
) -> Json<Vec<crate::models::TasteRule>> {
    Json(state.list_taste_rules())
}

async fn handle_compile_taste_rules(
    State(state): State<Arc<HubState>>,
    body: Option<Json<CompileTasteHttpRequest>>,
) -> Result<Json<crate::models::TasteCompileReport>, ApiError> {
    let min_occ = body.and_then(|Json(b)| b.min_occurrences);
    crate::taste_compiler::compile_taste_rules(&state, min_occ)
        .map(Json)
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e, false))
}

async fn handle_decide_taste_rule(
    State(state): State<Arc<HubState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<crate::models::TasteRuleDecisionRequest>,
) -> Result<Json<crate::models::TasteRule>, ApiError> {
    crate::taste_compiler::decide_taste_rule(&state, &id, req)
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_record_taste_signal(
    State(state): State<Arc<HubState>>,
    Json(req): Json<crate::models::RecordTasteSignalRequest>,
) -> Result<Json<crate::models::TasteSignal>, ApiError> {
    crate::taste_compiler::record_signal(&state, req)
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_list_speculative_inbox(
    State(state): State<Arc<HubState>>,
) -> Json<Vec<crate::models::SpeculativeItem>> {
    Json(state.list_speculative_inbox())
}

async fn handle_trigger_speculative(
    State(state): State<Arc<HubState>>,
    Json(req): Json<crate::models::TriggerSpeculativeRequest>,
) -> Result<Json<Option<crate::models::SpeculativeItem>>, ApiError> {
    crate::proactive::trigger_speculative_execution(state, req)
        .await
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_discard_speculative(
    State(state): State<Arc<HubState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<bool>, ApiError> {
    crate::proactive::discard_speculative_item(&state, &id)
        .map(Json)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, e, false))
}

async fn handle_cost_savings(
    State(state): State<Arc<HubState>>,
) -> Json<crate::models::CostSavingsReport> {
    Json(state.cost_savings_report())
}

async fn handle_events(
    State(state): State<Arc<HubState>>,
) -> Sse<impl Stream<Item = Result<Event, std::convert::Infallible>>> {
    let rx = state.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(event) => serde_json::to_string(&event)
            .ok()
            .map(|data| Ok(Event::default().data(data))),
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::{ACCEPT, CONTENT_TYPE};
    use uuid::Uuid;

    async fn spawn_test_hub() -> (std::path::PathBuf, Arc<HubState>, u16, tokio::task::JoinHandle<()>) {
        spawn_test_hub_with_config(PineburstConfig::default()).await
    }

    async fn spawn_test_hub_with_config(
        cfg: PineburstConfig,
    ) -> (std::path::PathBuf, Arc<HubState>, u16, tokio::task::JoinHandle<()>) {
        let dir = std::env::temp_dir().join(format!("pineburst-hub-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("src_sample.rs"),
            "pub fn hello() {\n    println!(\"hello\");\n}\n",
        )
        .unwrap();

        let state = Arc::new(HubState::new(dir.clone(), 0, cfg));
        let app = build_router(state.clone());
        let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        state.set_hub_port(port);

        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        (dir, state, port, handle)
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
        cwd: &str,
        session_id: Option<&str>,
        payload: Value,
    ) -> (reqwest::StatusCode, Option<String>, Option<Value>) {
        let mut req = client
            .post(url)
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json, text/event-stream")
            .header("X-Pineburst-Agent", agent)
            .header("X-Pineburst-Cwd", cwd)
            .json(&payload);
        if let Some(sid) = session_id {
            req = req.header("Mcp-Session-Id", sid);
        }
        let resp = req.send().await.unwrap();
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
        let text = resp.text().await.unwrap();
        let json_body = if text.trim().is_empty() {
            None
        } else if is_sse {
            Some(parse_sse_first_json(&text))
        } else {
            Some(serde_json::from_str(&text).unwrap())
        };
        (status, sid, json_body)
    }

    #[tokio::test]
    async fn rest_api_health_file_baseline_pulse_and_destructive_gating() {
        let (dir, state, port, handle) = spawn_test_hub().await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let base = format!("http://127.0.0.1:{port}");

        let health: Value = client.get(format!("{base}/health")).send().await.unwrap().json().await.unwrap();
        assert_eq!(health["ok"], true);
        assert_eq!(health["port"], port);

        let api_health: Value = client.get(format!("{base}/api/health")).send().await.unwrap().json().await.unwrap();
        assert_eq!(api_health["ok"], true);

        let file: FilePayload = client
            .get(format!("{base}/api/file?path=src_sample.rs"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(file.path, "src_sample.rs");
        assert!(state.file_baselines.contains_key("src_sample.rs"));

        let pulse: PulseCursor = client
            .post(format!("{base}/pulse"))
            .json(&json!({
                "agent_id": "claude-code",
                "action": "read",
                "path": "src_sample.rs",
                "start_line": 2
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(pulse.agent_id, "claude-code");
        assert_eq!(pulse.start_line, 2);

        let resp = client
            .post(format!("{base}/api/run"))
            .json(&json!({
                "command": "rm -rf /tmp/nonexistent",
                "destructive": true,
                "confirmed": false
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CONFLICT);
        let err_json: Value = resp.json().await.unwrap();
        assert_eq!(err_json["requires_confirmation"], true);

        let hooks: Value = client
            .get(format!("{base}/api/hooks/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(hooks["pulse_url"], format!("{base}/pulse"));

        handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn mcp_streamable_http_session_isolation_tools_and_resources() {
        let mut cfg = PineburstConfig::default();
        cfg.hooks.enabled = true;
        let (dir, state, port, handle) = spawn_test_hub_with_config(cfg).await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let mcp_url = format!("http://127.0.0.1:{port}/mcp");
        let cwd = dir.to_string_lossy().to_string();

        // Initialize claude-code session
        let (st, sid_claude, init_res) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &cwd,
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
        assert_eq!(st, StatusCode::OK);
        let sid_claude = sid_claude.expect("Mcp-Session-Id for claude-code");
        assert!(init_res.unwrap()["result"]["capabilities"]["tools"].is_object());

        let (st, _, _) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &cwd,
            Some(&sid_claude),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .await;
        assert_eq!(st, StatusCode::ACCEPTED);

        // Initialize codex session
        let (st, sid_codex, _) = mcp_post(
            &client,
            &mcp_url,
            "codex",
            &cwd,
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
        assert_eq!(st, StatusCode::OK);
        let sid_codex = sid_codex.expect("Mcp-Session-Id for codex");
        let _ = mcp_post(
            &client,
            &mcp_url,
            "codex",
            &cwd,
            Some(&sid_codex),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .await;

        // List tools
        let (_, _, tools_res) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &cwd,
            Some(&sid_claude),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }),
        )
        .await;
        let tool_names: Vec<String> = tools_res.unwrap()["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        assert!(tool_names.contains(&"pine_open".to_string()));
        assert!(tool_names.contains(&"pine_graph".to_string()));
        assert!(tool_names.contains(&"pine_burst".to_string()));
        assert!(tool_names.contains(&"pine_clear_burst".to_string()));

        // Both agents call pine_burst with the same widget_id and scope="agent"
        let (_, _, _) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &cwd,
            Some(&sid_claude),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "pine_burst",
                    "arguments": {
                        "widget_id": "runner",
                        "scope": "agent",
                        "title": "Claude Panel",
                        "components": [],
                        "ui_uri": "ui://pineburst/claude-app",
                        "ui_html": "<div>Claude App</div>"
                    }
                }
            }),
        )
        .await;

        let (_, _, _) = mcp_post(
            &client,
            &mcp_url,
            "codex",
            &cwd,
            Some(&sid_codex),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "pine_burst",
                    "arguments": {
                        "widget_id": "runner",
                        "scope": "agent",
                        "title": "Codex Panel",
                        "components": []
                    }
                }
            }),
        )
        .await;

        assert_eq!(state.widgets.len(), 2);
        assert!(state.widgets.contains_key("claude-code::runner"));
        assert!(state.widgets.contains_key("codex::runner"));

        // Verify distinct colors for claude-code and codex
        let claude_color = state.agents.get("claude-code").unwrap().color.clone();
        let codex_color = state.agents.get("codex").unwrap().color.clone();
        assert_ne!(claude_color, codex_color);

        // Read ui:// resource
        let (_, _, res_read) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &cwd,
            Some(&sid_claude),
            json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "resources/read",
                "params": { "uri": "ui://pineburst/claude-app" }
            }),
        )
        .await;
        let contents = &res_read.unwrap()["result"]["contents"][0];
        assert_eq!(contents["text"], "<div>Claude App</div>");

        // pine_open populates baseline & location
        let (_, _, _) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &cwd,
            Some(&sid_claude),
            json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {
                    "name": "pine_open",
                    "arguments": {
                        "path": "src_sample.rs",
                        "start_line": 1,
                        "end_line": 3,
                        "title": "Hello fn",
                        "note": "Entry point"
                    }
                }
            }),
        )
        .await;
        assert_eq!(state.active_location.read().unwrap().as_ref().unwrap().path, "src_sample.rs");
        assert!(state.file_baselines.contains_key("src_sample.rs"));

        // pine_clear_burst only removes claude-code's widget
        let (_, _, _) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &cwd,
            Some(&sid_claude),
            json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": {
                    "name": "pine_clear_burst",
                    "arguments": { "widget_id": "runner" }
                }
            }),
        )
        .await;
        assert!(!state.widgets.contains_key("claude-code::runner"));
        assert!(state.widgets.contains_key("codex::runner"));

        handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn run_git(cwd: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(cwd)
            .output()
            .expect("git command");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[tokio::test]
    async fn board_trajectory_and_worktree_diff_isolation_rest_and_mcp() {
        let base_dir =
            std::env::temp_dir().join(format!("pineburst-hub-wt-{}", Uuid::new_v4()));
        let main_repo = base_dir.join("main");
        let wt_repo = base_dir.join("wt-codex");
        std::fs::create_dir_all(&main_repo).unwrap();

        run_git(&main_repo, &["init", "-b", "main"]);
        run_git(&main_repo, &["config", "user.email", "test@example.com"]);
        run_git(&main_repo, &["config", "user.name", "Test"]);
        std::fs::write(main_repo.join("lib.rs"), "pub fn v() -> i32 { 1 }\n").unwrap();
        run_git(&main_repo, &["add", "lib.rs"]);
        run_git(&main_repo, &["commit", "-m", "initial"]);
        run_git(
            &main_repo,
            &["worktree", "add", "-b", "feat/codex", wt_repo.to_str().unwrap()],
        );

        let state = Arc::new(HubState::new(
            main_repo.clone(),
            0,
            PineburstConfig::default(),
        ));
        let app = build_router(state.clone());
        let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        state.set_hub_port(port);
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let base_url = format!("http://127.0.0.1:{port}");
        let mcp_url = format!("{base_url}/mcp");
        let wt_canon = wt_repo.canonicalize().unwrap();
        let wt_str = wt_canon.to_string_lossy().to_string();

        // Modify lib.rs in codex's linked worktree only
        std::fs::write(wt_canon.join("lib.rs"), "pub fn v() -> i32 { 42 }\n").unwrap();

        let pulse: PulseCursor = client
            .post(format!("{base_url}/pulse"))
            .json(&json!({
                "agent_id": "codex",
                "cwd": wt_str,
                "action": "edit",
                "path": "lib.rs",
                "start_line": 1
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(pulse.branch_name.as_deref(), Some("feat/codex"));
        assert_eq!(pulse.worktree_path.as_deref(), Some(wt_str.as_str()));

        // Primary diffs remain clean; worktree_diffs has isolated diff for codex's worktree
        assert!(state.diffs.is_empty());
        let wt_file: FilePayload = client
            .get(format!("{base_url}/api/file?path=lib.rs&agent_id=codex"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(wt_file.content.contains("42"));
        assert_eq!(wt_file.diffs.len(), 1);
        assert_eq!(wt_file.branch_name.as_deref(), Some("feat/codex"));

        let main_file: FilePayload = client
            .get(format!("{base_url}/api/file?path=lib.rs"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(main_file.content.contains("1"));
        assert!(main_file.diffs.is_empty());

        // REST board post & read
        let posted: BoardMessage = client
            .post(format!("{base_url}/api/board"))
            .json(&json!({
                "from_agent": "codex",
                "to_agent": "claude-code",
                "content": "Updated @claude-code on feat/codex",
                "related_path": "lib.rs"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(posted.id, 1);
        assert_eq!(posted.related_path.as_deref(), Some("lib.rs"));

        let board_for_claude: Vec<BoardMessage> = client
            .get(format!(
                "{base_url}/api/board?agent_id=claude-code&mention_only=true"
            ))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(board_for_claude.len(), 1);

        // MCP board tools
        let (st, sid_opt, _) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &main_repo.to_string_lossy(),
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
        assert_eq!(st, StatusCode::OK);
        let sid = sid_opt.unwrap();
        let _ = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &main_repo.to_string_lossy(),
            Some(&sid),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .await;

        let (_, _, mcp_read) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &main_repo.to_string_lossy(),
            Some(&sid),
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
        let read_txt = mcp_read.unwrap()["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string();
        let read_val: Value = serde_json::from_str(&read_txt).unwrap();
        assert_eq!(read_val["count"], 1);

        let (_, _, _) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &main_repo.to_string_lossy(),
            Some(&sid),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "pine_board_post",
                    "arguments": {
                        "to_agent": "codex",
                        "content": "Acknowledged @codex",
                        "related_path": "lib.rs"
                    }
                }
            }),
        )
        .await;

        let traj: Vec<TrajectoryEvent> = client
            .get(format!("{base_url}/api/trajectory?agent_id=codex"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(traj.len(), 1);
        assert_eq!(traj[0].branch_name.as_deref(), Some("feat/codex"));

        handle.abort();
        let _ = std::fs::remove_dir_all(&base_dir);
    }

    #[tokio::test]
    async fn poteto_lever_and_worker_verify_rest_and_mcp_endpoints() {
        let (dir, state, port, handle) = spawn_test_hub().await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let base_url = format!("http://127.0.0.1:{port}");
        let mcp_url = format!("{base_url}/mcp");

        let (st, sid_opt, _) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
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
        assert_eq!(st, StatusCode::OK);
        let sid = sid_opt.unwrap();
        let _ = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
            Some(&sid),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .await;

        // 1. pine_burst with kind: "lever" persists to .pineburst.json and runs via pine_run_lever + REST
        let (_, _, burst_res) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
            Some(&sid),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "pine_burst",
                    "arguments": {
                        "widget_id": "verify-lever",
                        "scope": "global",
                        "kind": "lever",
                        "title": "Verify Lever",
                        "components": [
                            { "type": "button", "id": "echo", "label": "Echo", "command": "echo ok-{{tag}}" },
                            { "type": "button", "id": "danger", "label": "Danger", "command": "rm -rf /tmp/x", "destructive": true }
                        ]
                    }
                }
            }),
        )
        .await;
        let burst_txt = burst_res.unwrap()["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string();
        let burst_val: Value = serde_json::from_str(&burst_txt).unwrap();
        assert_eq!(burst_val["kind"], "lever");
        assert!(dir.join(".pineburst.json").exists());

        let (_, _, lever_mcp_res) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
            Some(&sid),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "pine_run_lever",
                    "arguments": {
                        "widget_id": "verify-lever",
                        "button_id": "echo",
                        "inputs": { "tag": "mcp" }
                    }
                }
            }),
        )
        .await;
        let lever_txt = lever_mcp_res.unwrap()["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string();
        let lever_val: Value = serde_json::from_str(&lever_txt).unwrap();
        assert_eq!(lever_val["passed"], true);
        assert_eq!(lever_val["stdout"].as_str().unwrap().trim(), "ok-mcp");

        // REST destructive guard -> 409 Conflict
        let conflict_resp = client
            .post(format!("{base_url}/api/levers/run"))
            .json(&json!({
                "widget_id": "verify-lever",
                "button_id": "danger",
                "confirmed": false
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(conflict_resp.status(), StatusCode::CONFLICT);

        // 2. Register worker with tier & verify_cmd, dispatch, then re-run verify via REST
        let (_, _, _) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
            Some(&sid),
            json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "pine_register_worker",
                    "arguments": {
                        "id": "fast-verifier",
                        "display_name": "Fast Verifier",
                        "role": "Verifier",
                        "tier": "fast",
                        "verify_cmd": "test -f src_sample.rs",
                        "max_verify_retries": 0,
                        "max_diff_lines": 50,
                        "runner": {
                            "type": "cli",
                            "command": "sh",
                            "args": ["-c", "echo ran"]
                        }
                    }
                }
            }),
        )
        .await;

        let (_, _, disp_res) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
            Some(&sid),
            json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {
                    "name": "pine_dispatch_worker",
                    "arguments": {
                        "worker_id": "fast-verifier",
                        "task": "Verify sample",
                        "acceptance_criteria": "src_sample.rs exists",
                        "wait_for_result": true
                    }
                }
            }),
        )
        .await;
        let disp_txt = disp_res.unwrap()["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string();
        let disp_val: Value = serde_json::from_str(&disp_txt).unwrap();
        assert_eq!(disp_val["status"], "verified");
        assert_eq!(disp_val["verified"], true);

        let rerun_resp: WorkerJob = client
            .post(format!("{base_url}/api/workers/fast-verifier/verify"))
            .json(&json!({}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(rerun_resp.verified);
        assert_eq!(rerun_resp.verify_attempts, 2);
        assert!(state.workers.contains_key("fast-verifier"));

        handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn mcp_prompts_resources_new_tools_and_rest_routes_end_to_end() {
        let mut cfg = PineburstConfig::default();
        cfg.librarian.enabled = true;
        cfg.gatekeeper.enabled = true;
        cfg.proactive.enabled = true;
        cfg.orchestration.enabled = true;
        let (dir, state, port, handle) = spawn_test_hub_with_config(cfg).await;
        let dir2 = std::env::temp_dir().join(format!("pineburst-hub-ws2-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir2).unwrap();
        std::fs::write(dir2.join("README.md"), "# Workspace 2\n").unwrap();

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let base_url = format!("http://127.0.0.1:{port}");
        let mcp_url = format!("{base_url}/mcp");

        // Initialize MCP session
        let (st, sid_opt, init_res) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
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
        assert_eq!(st, StatusCode::OK);
        let sid = sid_opt.unwrap();
        let init_val = init_res.unwrap();
        assert!(init_val["result"]["capabilities"]["prompts"].is_object());
        assert!(init_val["result"]["capabilities"]["resources"].is_object());

        let _ = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
            Some(&sid),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .await;

        // Verify all 10 new tools appear in tools/list
        let (_, _, tools_res) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
            Some(&sid),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }),
        )
        .await;
        let tool_names: Vec<String> = tools_res.unwrap()["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        for expected in [
            "pine_catalog",
            "pine_brief",
            "pine_librarian_audit",
            "pine_librarian_tidy",
            "pine_research_save",
            "pine_research_list",
            "pine_claim",
            "pine_release",
            "pine_resources",
            "pine_proactive_status",
        ] {
            assert!(
                tool_names.contains(&expected.to_string()),
                "missing tool {expected} in {tool_names:?}"
            );
        }

        // Verify resources/list & resources/read for pine://catalog, pine://orchestration, pine://orchestration/playbooks
        let (_, _, res_list) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
            Some(&sid),
            json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/list", "params": {} }),
        )
        .await;
        let uris: Vec<String> = res_list.unwrap()["result"]["resources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["uri"].as_str().unwrap().to_string())
            .collect();
        assert!(uris.contains(&"pine://catalog".to_string()));
        assert!(uris.contains(&"pine://orchestration".to_string()));
        assert!(uris.contains(&"pine://orchestration/playbooks".to_string()));

        let (_, _, cat_read) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
            Some(&sid),
            json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "resources/read",
                "params": { "uri": "pine://catalog" }
            }),
        )
        .await;
        let cat_text = cat_read.unwrap()["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(cat_text.contains("src_sample.rs"));

        // Verify prompts/list & prompts/get for pine_orchestrate
        let (_, _, prompts_list) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
            Some(&sid),
            json!({ "jsonrpc": "2.0", "id": 5, "method": "prompts/list", "params": {} }),
        )
        .await;
        let prompt_names: Vec<String> = prompts_list.unwrap()["result"]["prompts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap().to_string())
            .collect();
        assert!(prompt_names.contains(&"pine_orchestrate".to_string()));

        let (_, _, prompt_get) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
            Some(&sid),
            json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "prompts/get",
                "params": {
                    "name": "pine_orchestrate",
                    "arguments": { "task_type": "feature", "goal": "Verify wiring" }
                }
            }),
        )
        .await;
        let prompt_msg = prompt_get.unwrap()["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(prompt_msg.contains("Verify wiring"));
        assert!(prompt_msg.contains("Pineburst Orchestration"));

        // Test pine_claim -> pine_resources -> pine_release
        let (_, _, claim_res) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
            Some(&sid),
            json!({
                "jsonrpc": "2.0",
                "id": 7,
                "method": "tools/call",
                "params": {
                    "name": "pine_claim",
                    "arguments": { "resource": "file:src_sample.rs", "mode": "write" }
                }
            }),
        )
        .await;
        let claim_val: Value = serde_json::from_str(
            claim_res.unwrap()["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(claim_val["status"], "granted");
        let lease_id = claim_val["lease"]["lease_id"].as_str().unwrap().to_string();

        let leases_rest: Vec<ResourceLease> = client
            .get(format!("{base_url}/api/leases"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(leases_rest.len(), 1);

        let deleted: bool = client
            .delete(format!("{base_url}/api/leases/{lease_id}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(deleted);

        // Test REST endpoints: /api/catalog, /api/briefing, /api/orchestration/skill, /api/proactive/*, /api/workspace/switch
        let cat_rest: CatalogSnapshot = client
            .get(format!("{base_url}/api/catalog?refresh=true"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(cat_rest.entries.iter().any(|e| e.path == "src_sample.rs"));

        let brief_rest: BriefingPackage = client
            .post(format!("{base_url}/api/briefing"))
            .json(&json!({ "task": "Inspect hello", "max_tokens": 1200 }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(brief_rest.task, "Inspect hello");

        let skill_rest: Value = client
            .get(format!("{base_url}/api/orchestration/skill"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(skill_rest["content"]
            .as_str()
            .unwrap()
            .contains("Pineburst Orchestration Protocol"));

        let snoozed: ProactiveStatus = client
            .post(format!("{base_url}/api/proactive/snooze"))
            .json(&json!({ "minutes": 15 }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(snoozed.snoozed_until.is_some());

        let muted: ProactiveStatus = client
            .post(format!("{base_url}/api/proactive/mute"))
            .json(&json!({ "trigger_id": "hygiene_alert", "muted": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(muted.muted_triggers.contains(&ProactiveTriggerId::HygieneAlert));

        let switched: HubStateSnapshot = client
            .post(format!("{base_url}/api/workspace/switch"))
            .json(&json!({ "workspace_root": dir2.to_string_lossy() }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            PathBuf::from(&switched.workspace_root),
            dir2.canonicalize().unwrap()
        );
        assert_eq!(state.workspace_root(), dir2.canonicalize().unwrap());

        handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[tokio::test]
    async fn mcp_default_config_hides_opt_in_tools_and_returns_disabled_json() {
        let (dir, _state, port, handle) = spawn_test_hub().await;
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname=\"demo\"\n").unwrap();

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let base_url = format!("http://127.0.0.1:{port}");
        let mcp_url = format!("{base_url}/mcp");

        let (st, sid_opt, _) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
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
        assert_eq!(st, StatusCode::OK);
        let sid = sid_opt.unwrap();
        let _ = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
            Some(&sid),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .await;

        let (_, _, tools_res) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
            Some(&sid),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }),
        )
        .await;
        let tool_names: Vec<String> = tools_res.unwrap()["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(tool_names.len(), 25);
        assert!(tool_names.contains(&"pine_open".to_string()));
        assert!(tool_names.contains(&"pine_orchestrate_run".to_string()));
        assert!(tool_names.contains(&"pine_orchestrate_status".to_string()));
        assert!(tool_names.contains(&"pine_orchestrate_resume".to_string()));
        assert!(tool_names.contains(&"pine_race_dispatch".to_string()));
        assert!(tool_names.contains(&"pine_adversarial_verify".to_string()));
        assert!(tool_names.contains(&"pine_decision_card".to_string()));
        assert!(tool_names.contains(&"pine_taste_compile".to_string()));
        assert!(!tool_names.contains(&"pine_catalog".to_string()));
        assert!(!tool_names.contains(&"pine_claim".to_string()));
        assert!(!tool_names.contains(&"pine_proactive_status".to_string()));

        // Calling a disabled opt-in tool returns normal result with structured disabled JSON
        let (call_st, _, call_res) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &dir.to_string_lossy(),
            Some(&sid),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "pine_catalog", "arguments": {} }
            }),
        )
        .await;
        assert_eq!(call_st, StatusCode::OK);
        let call_val = call_res.unwrap();
        assert_ne!(call_val["result"]["isError"], true);
        let payload: Value = serde_json::from_str(
            call_val["result"]["content"][0]["text"].as_str().unwrap(),
        )
        .unwrap();
        assert_eq!(payload["status"], "disabled");
        assert_eq!(payload["module"], "librarian");
        assert_eq!(
            payload["hint"],
            "Enable librarian.enabled in .pineburst.json or Settings > Advanced Modules."
        );

        // Onboarding detect & CLI status HTTP routes
        let detect: Value = client
            .get(format!("{base_url}/api/onboarding/detect"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(detect["has_config_file"], false);
        assert_eq!(detect["is_standby_workspace"], false);
        assert_eq!(detect["suggested_verify_cmd"]["command"], "cargo test");
        assert!(detect["cli_status"]["symlink_path"].is_string());

        let cli_status: Value = client
            .get(format!("{base_url}/api/setup/cli-status"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(cli_status["symlink_path"].is_string());

        handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn empty_board_post_rejected_on_rest_and_mcp() {
        let (dir, state, port, handle) = spawn_test_hub().await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let base_url = format!("http://127.0.0.1:{port}");
        let mcp_url = format!("{base_url}/mcp");
        let cwd = dir.to_string_lossy().to_string();

        // REST empty / whitespace post -> 400 Bad Request
        let rest_resp = client
            .post(format!("{base_url}/api/board"))
            .json(&json!({
                "from_agent": "user",
                "content": "   \n\t  "
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(rest_resp.status(), StatusCode::BAD_REQUEST);
        assert!(state.read_board_messages(None, None, false).is_empty());

        // MCP pine_board_post empty / whitespace -> tool error
        let (init_st, sid, _) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &cwd,
            None,
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": {},
                    "clientInfo": {"name": "claude-code", "version": "1.0"}
                }
            }),
        )
        .await;
        assert_eq!(init_st, StatusCode::OK);
        let sid = sid.expect("mcp-session-id");
        let _ = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &cwd,
            Some(&sid),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .await;

        let (call_st, _, call_res) = mcp_post(
            &client,
            &mcp_url,
            "claude-code",
            &cwd,
            Some(&sid),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "pine_board_post",
                    "arguments": { "content": "   " }
                }
            }),
        )
        .await;
        assert_eq!(call_st, StatusCode::OK);
        let val = call_res.unwrap();
        assert_eq!(val["result"]["isError"], true);
        assert!(state.read_board_messages(None, None, false).is_empty());

        handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

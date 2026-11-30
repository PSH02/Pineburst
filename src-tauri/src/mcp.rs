use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::*,
    service::{NotificationContext, Peer, RequestContext},
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::librarian::SaveResearchRequest;
use crate::models::{
    AdversarialVerifyRequest, AgentSession, AgentStatus, BurstComponent, BurstScope, BurstWidget,
    BurstWidgetKind, ClaimRequest, DecisionCardRequest, DispatchWorkerRequest, LeaseMode,
    PineburstConfig, RaceDispatchRequest, ResearchStatus, RunLeverRequest, TrajectoryKind,
    WorkerConfig, WorkerRunnerConfig, WorkerTier, WorktreeDiscardRequest, WorktreeLandRequest,
    WorktreePreflightRequest,
};
use crate::models::{ResolveReviewsRequest, ReviewQuery};
use crate::state::HubState;
use crate::worktree;

#[derive(Debug, Deserialize, JsonSchema)]
struct ConfirmedWorktreeLand {
    #[serde(flatten)]
    request: WorktreeLandRequest,
    /// Set to true only after the user explicitly approves the landing.
    #[serde(default)]
    confirmed: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ConfirmedWorktreeDiscard {
    #[serde(flatten)]
    request: WorktreeDiscardRequest,
    /// Set to true only after the user explicitly approves discarding the worktree.
    #[serde(default)]
    confirmed: bool,
}

fn worktree_tool_result<T: serde::Serialize>(
    result: Result<T, worktree::LandingError>,
) -> Result<CallToolResult, McpError> {
    match result {
        Ok(value) => Ok(CallToolResult::success(vec![ContentBlock::json(value)?])),
        Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(
            err.to_string(),
        )])),
    }
}

fn worktree_confirmation_required() -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(
        "CONFIRMATION_REQUIRED: Worktree mutation requires explicit user approval and confirmed: true.",
    )])
}

fn orchestration_next_hint(run: &crate::models::OrchestrationRun) -> String {
    use crate::models::OrchestrationPhase as P;
    match run.phase {
        P::ReadyToLand => "Show the decision summary to the user. Land only after explicit approval via pine_worktree_land(confirmed: true).".to_string(),
        P::AwaitingApproval if run.agent_handoff.is_some() => "No worker could execute this run: follow agent_handoff yourself, then verify with pine_run_lever.".to_string(),
        P::AwaitingApproval => "Ask the user: pine_orchestrate_resume action=approve | retry | escalate | cancel.".to_string(),
        P::Failed => "Report the failure; offer pine_orchestrate_resume action=retry or escalate.".to_string(),
        P::Cancelled => "Run cancelled; leases released.".to_string(),
        _ => "Run is executing; poll pine_orchestrate_status.".to_string(),
    }
}

const MCP_APP_MIME_TYPE: &str = "text/html;profile=mcp-app";

pub fn opt_in_tool_disabled_module(tool_name: &str, cfg: &PineburstConfig) -> Option<&'static str> {
    match tool_name {
        "pine_graph" => (!cfg.hooks.enabled && !cfg.librarian.enabled).then_some("hooks"),
        "pine_catalog"
        | "pine_brief"
        | "pine_librarian_audit"
        | "pine_librarian_tidy"
        | "pine_research_save"
        | "pine_research_list" => (!cfg.librarian.enabled).then_some("librarian"),
        "pine_claim" | "pine_release" | "pine_resources" => {
            (!cfg.gatekeeper.enabled).then_some("gatekeeper")
        }
        "pine_proactive_status" => (!cfg.proactive.enabled).then_some("proactive"),
        "pine_semantic_graph" | "pine_semantic_graph_save_labels" => {
            (!cfg.semantic_graph.enabled).then_some("semantic_graph")
        }
        _ => None,
    }
}

pub fn is_tool_enabled(tool_name: &str, cfg: &PineburstConfig) -> bool {
    opt_in_tool_disabled_module(tool_name, cfg).is_none()
}

pub fn disabled_tool_response(module: &str) -> Result<CallToolResult, McpError> {
    let payload = serde_json::json!({
        "status": "disabled",
        "module": module,
        "hint": format!(
            "Enable {module}.enabled in .pineburst.json or Settings > Advanced Modules."
        ),
    });
    let content = ContentBlock::json(payload)?;
    Ok(CallToolResult::success(vec![content]))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineOpenParams {
    /// File path (relative to workspace root or absolute)
    pub path: String,
    /// 1-based start line to highlight
    pub start_line: u32,
    /// 1-based end line to highlight (defaults to start_line)
    #[serde(default)]
    pub end_line: Option<u32>,
    /// Optional short title for the opened code location
    #[serde(default)]
    pub title: Option<String>,
    /// Optional inline explanation note displayed at the highlighted range
    #[serde(default)]
    pub note: Option<String>,
    /// Whether to focus the code viewer on this location (defaults to true)
    #[serde(default)]
    pub focus: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineGraphParams {
    /// File path containing the target symbol
    pub path: String,
    /// Symbol name (function, struct, class, method) to inspect
    pub symbol_name: String,
    /// Traversal depth (1 or 2; defaults to 1)
    #[serde(default)]
    pub depth: Option<u32>,
    /// Include matching documentation & research nodes connected to code symbols
    #[serde(default)]
    pub include_docs: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineSemanticGraphParams {
    /// "workspace" (default), "dir:<path>", or "worktree:<worker_id|abs path>"
    #[serde(default)]
    pub scope: Option<String>,
    /// Node id to drill into: returns it with its ancestors, direct children and full evidence
    #[serde(default)]
    pub focus_node_id: Option<String>,
    /// Deepest level to include: "l3", "l2" (default: L3+L2 big picture), or "l1"
    #[serde(default)]
    pub max_level: Option<crate::models::SemanticLevel>,
    /// Include nodes whose code changed since their last summary (default true)
    #[serde(default)]
    pub include_stale: Option<bool>,
    /// Rebuild before reading. With a configured summarizer worker this re-summarizes changed
    /// nodes (slower); otherwise it refreshes the static skeleton and heuristic labels.
    #[serde(default)]
    pub refresh: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineSemanticSaveLabelsParams {
    /// Scope the labels belong to (default "workspace")
    #[serde(default)]
    pub scope: Option<String>,
    /// Node labels: verb+object phrase (≤15 chars) revealing input/state change/output, plus a 1–2 sentence summary
    #[serde(default)]
    pub labels: Vec<crate::branch::semantic::ExternalNodeLabel>,
    /// Optional roll-up edge labels describing the caller's intent
    #[serde(default)]
    pub edge_labels: Vec<crate::branch::semantic::ExternalEdgeLabel>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineBurstParams {
    /// Unique identifier for this Burst widget
    pub widget_id: String,
    /// Scope: "agent" (isolated per agent session) or "global" (shared)
    pub scope: BurstScope,
    /// Display title for the Burst widget
    pub title: String,
    /// Declarative Burst components (buttons, checkboxes, inputs, selects, text, badges, dividers, ui_resource)
    #[serde(default)]
    pub components: Vec<BurstComponent>,
    /// Optional MCP Apps resource URI (e.g. "ui://pineburst/my-widget")
    #[serde(default)]
    pub ui_uri: Option<String>,
    /// Optional inline HTML content served for ui_uri
    #[serde(default)]
    pub ui_html: Option<String>,
    /// Widget kind: "action" (ephemeral action card) or "lever" (persisted verification lever)
    #[serde(default)]
    pub kind: Option<BurstWidgetKind>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineClearBurstParams {
    /// Widget ID to remove
    pub widget_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineBoardPostParams {
    /// Optional recipient agent ID (e.g. "codex" or "all")
    #[serde(default)]
    pub to_agent: Option<String>,
    /// Message content to post on the shared collaboration board
    pub content: String,
    /// Optional workspace or worktree file path related to this message
    #[serde(default)]
    pub related_path: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineBoardReadParams {
    /// Only return messages with id greater than since_id
    #[serde(default)]
    pub since_id: Option<u64>,
    /// If true, return only messages directed to this agent or @all
    #[serde(default)]
    pub mention_only: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineListWorkersParams {
    /// Whether to include disabled workers in the response (defaults to true)
    #[serde(default)]
    pub include_disabled: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineRegisterWorkerParams {
    /// Optional worker identifier (auto-derived from role/display_name if omitted)
    #[serde(default)]
    pub id: Option<String>,
    /// Human-readable display name
    pub display_name: String,
    /// Worker role description (e.g. "Code Reviewer", "Test Runner")
    pub role: String,
    /// Runner configuration ("cli" or "openai_compatible")
    pub runner: WorkerRunnerConfig,
    /// Optional fruit icon name (e.g. "orange", "peach", "lemon", "cherry", "apple", "grape", "strawberry", "blueberry")
    #[serde(default)]
    pub fruit_icon: Option<String>,
    /// Provision an isolated git worktree under .pineburst-worktrees/<id> on dispatch
    #[serde(default)]
    pub auto_worktree: Option<bool>,
    /// Fallback worker ID to delegate to if this worker is disabled or exhausted
    #[serde(default)]
    pub fallback_worker_id: Option<String>,
    /// Whether this worker is enabled (defaults to true)
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Worker capability tier: "heavy", "standard" (default), or "fast"
    #[serde(default)]
    pub tier: Option<WorkerTier>,
    /// Model family identifier (e.g. "anthropic", "openai", "google", "deepseek", "local") to enforce cross-family adversarial verification
    #[serde(default)]
    pub model_family: Option<String>,
    /// Default verification shell command run after worker completion
    #[serde(default)]
    pub verify_cmd: Option<String>,
    /// Maximum automatic self-correction retries when verification fails (defaults to 0)
    #[serde(default)]
    pub max_verify_retries: Option<u32>,
    /// Optional diff line threshold for Blast Radius Warning
    #[serde(default)]
    pub max_diff_lines: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineRemoveWorkerParams {
    /// Worker ID to remove
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineToggleWorkerParams {
    /// Worker ID to toggle; omit to toggle the master Worker Pool switch
    #[serde(default)]
    pub id: Option<String>,
    /// Target enabled state
    pub enabled: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineDispatchWorkerParams {
    /// Registered worker ID or routing selector ("auto", "fast", "standard", "heavy", "reviewer", "breaker"). Omit or pass "auto" to auto-select the best Standby worker.
    #[serde(default)]
    pub worker_id: Option<String>,
    /// Task prompt / instructions for the worker
    pub task: String,
    /// Optional workspace file path related to the task
    #[serde(default)]
    pub related_path: Option<String>,
    /// Wait for the worker (and any automatic fallback) to finish before returning (defaults to true)
    #[serde(default)]
    pub wait_for_result: Option<bool>,
    /// Optional verification shell command overriding worker and pool defaults
    #[serde(default)]
    pub verify_cmd: Option<String>,
    /// Optional explicit acceptance criteria included in the worker prompt
    #[serde(default)]
    pub acceptance_criteria: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineOrchestrateRunParams {
    /// Overall goal of the run (one subtask unless `subtasks` is given)
    pub goal: String,
    /// Playbook: feature | bugfix | refactor | review | custom key. Inferred from the goal when omitted.
    #[serde(default)]
    pub task_type: Option<String>,
    /// Execution mode: single | parallel_subtasks | race (defaults to the playbook / subtask count)
    #[serde(default)]
    pub mode: Option<crate::models::ExecutionMode>,
    /// Optional explicit subtasks [{task, related_path?}] executed in parallel (max_parallel_tasks)
    #[serde(default)]
    pub subtasks: Vec<crate::models::OrchestrationSubtaskInput>,
    /// Files/directories to orient on and lease while the run executes
    #[serde(default)]
    pub focus_paths: Vec<String>,
    /// Verification command run after each worker attempt
    #[serde(default)]
    pub verify_cmd: Option<String>,
    /// Acceptance criteria appended to every worker task
    #[serde(default)]
    pub acceptance_criteria: Option<String>,
    /// Wait until the run stops (ready_to_land / awaiting_approval / failed). Defaults to true.
    #[serde(default)]
    pub wait_for_result: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineOrchestrateStatusParams {
    /// Run ID; omit to get the active run plus recent runs
    #[serde(default)]
    pub run_id: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineOrchestrateResumeParams {
    /// Run ID returned by pine_orchestrate_run
    pub run_id: String,
    /// approve | retry | escalate | cancel. `approve` never lands; landing stays pine_worktree_land(confirmed: true).
    pub action: crate::models::OrchestrationAction,
    /// Optional note recorded in the phase history
    #[serde(default)]
    pub note: Option<String>,
    /// Wait for retry/escalate to finish (defaults to true)
    #[serde(default)]
    pub wait_for_result: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineTasteCompileParams {
    /// Minimum signal occurrences required to propose a rule (defaults to 1)
    #[serde(default)]
    pub min_occurrences: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineWorkerStatusParams {
    /// Worker job ID returned by pine_dispatch_worker
    pub job_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineRunLeverParams {
    /// Lever widget ID
    pub widget_id: String,
    /// Button component ID within the lever widget
    pub button_id: String,
    /// Optional template input values for {{key}} command interpolation
    #[serde(default)]
    pub inputs: Option<HashMap<String, serde_json::Value>>,
    /// Explicit confirmation if the lever command is destructive
    #[serde(default)]
    pub confirmed: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineCatalogParams {
    /// Optional search query across paths, headers, symbols, or kinds
    #[serde(default)]
    pub query: Option<String>,
    /// Optional filter scope ("all", "docs", "code", or path prefix)
    #[serde(default)]
    pub scope: Option<String>,
    /// Whether to include documentation entries (defaults to true)
    #[serde(default)]
    pub include_docs: Option<bool>,
    /// Whether to include active research documents (defaults to true)
    #[serde(default)]
    pub include_research: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineBriefParams {
    /// Task or objective description for context compression
    pub task: String,
    /// Optional paths to prioritize in the briefing
    #[serde(default)]
    pub focus_paths: Option<Vec<String>>,
    /// Maximum token budget for the briefing package
    #[serde(default)]
    pub max_tokens: Option<u32>,
    /// Optional worker summarization toggle
    #[serde(default)]
    pub summarize: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineLibrarianAuditParams {
    /// Audit target path or category ("docs", "folders", "research", "debt", "all")
    pub target: String,
    /// Optional audit scope ("docs" | "folders" | "research" | "debt" | "all")
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineLibrarianTidyParams {
    /// Tidy plan ID produced by pine_librarian_audit
    pub plan_id: String,
    /// If true, preview the plan without executing moves
    #[serde(default)]
    pub dry_run: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineResearchSaveParams {
    /// Research topic title
    pub topic: String,
    /// Key findings and evidence
    pub findings: String,
    /// Optional architectural or implementation decision
    #[serde(default)]
    pub decision: Option<String>,
    /// Optional rejected alternatives and reasons
    #[serde(default)]
    pub rejected_options: Option<String>,
    /// Related repository file paths
    #[serde(default)]
    pub related_paths: Option<Vec<String>>,
    /// Related package/crate dependencies for staleness checks
    #[serde(default)]
    pub related_deps: Option<Vec<String>>,
    /// Search tags
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// Reference URLs or source citations
    #[serde(default)]
    pub sources: Option<Vec<String>>,
    /// Expiration window in days (defaults to config.research.default_expires_after_days)
    #[serde(default)]
    pub expires_after_days: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineResearchListParams {
    /// Optional search query across topic, tags, decision, or content
    #[serde(default)]
    pub query: Option<String>,
    /// Optional status filter ("draft", "active", "superseded", "archived", "all")
    #[serde(default)]
    pub status: Option<String>,
    /// Whether to include stale docs in results (defaults to true)
    #[serde(default)]
    pub include_stale: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineClaimParams {
    /// Resource identifier (e.g. "file:src/main.rs", "dir:src", "port:3000", "build:cargo", "action:git_push")
    pub resource: String,
    /// Lease mode: "read", "write", or "exclusive"
    pub mode: LeaseMode,
    /// Optional lease TTL in seconds
    #[serde(default)]
    pub ttl_sec: Option<u64>,
    /// Optional reason for claiming the resource
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineReleaseParams {
    /// Specific lease ID to release
    #[serde(default)]
    pub lease_id: Option<String>,
    /// Resource identifier to release for the calling agent
    #[serde(default)]
    pub resource: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PineResourcesParams {
    /// Optional resource prefix filter (e.g. "file:", "build:", "gpu:")
    #[serde(default)]
    pub prefix: Option<String>,
}

#[derive(Clone)]
pub struct PineburstMcpServer {
    pub state: Arc<HubState>,
    pub default_agent_id: Option<String>,
    roots_cwd: Arc<tokio::sync::RwLock<Option<String>>>,
    tool_router: ToolRouter<Self>,
}

pub type PineburstMcp = PineburstMcpServer;

fn decode_file_uri(uri: &str) -> Option<String> {
    let raw = uri.trim().strip_prefix("file://")?;
    let path_part = raw.strip_prefix("localhost").unwrap_or(raw);
    let mut bytes = Vec::with_capacity(path_part.len());
    let raw_bytes = path_part.as_bytes();
    let mut i = 0;
    while i < raw_bytes.len() {
        if raw_bytes[i] == b'%' && i + 2 < raw_bytes.len() {
            if let (Some(h), Some(l)) = (
                (raw_bytes[i + 1] as char).to_digit(16),
                (raw_bytes[i + 2] as char).to_digit(16),
            ) {
                bytes.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        bytes.push(raw_bytes[i]);
        i += 1;
    }
    let decoded = String::from_utf8(bytes).ok()?;
    let trimmed = decoded.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

impl PineburstMcpServer {
    pub fn new(state: Arc<HubState>, default_agent_id: Option<String>) -> Self {
        Self {
            state,
            default_agent_id,
            roots_cwd: Arc::new(tokio::sync::RwLock::new(None)),
            tool_router: Self::tool_router(),
        }
    }

    fn extract_headers_from_extensions(ext: &Extensions) -> (Option<String>, Option<String>) {
        let Some(parts) = ext.get::<axum::http::request::Parts>() else {
            return (None, None);
        };
        let agent = parts
            .headers
            .get("x-pineburst-agent")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let cwd = parts
            .headers
            .get("x-pineburst-cwd")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        (agent, cwd)
    }

    fn extract_headers(ctx: &RequestContext<RoleServer>) -> (Option<String>, Option<String>) {
        Self::extract_headers_from_extensions(&ctx.extensions)
    }

    async fn maybe_register_project_from_candidates(
        &self,
        header_cwd: Option<&str>,
        roots_cwd: Option<&str>,
        arg_abs_path: Option<&str>,
    ) {
        let candidate = header_cwd
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                roots_cwd
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
            })
            .or_else(|| {
                arg_abs_path
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && Path::new(s).is_absolute())
                    .map(ToOwned::to_owned)
            });

        let Some(cand) = candidate else {
            return;
        };

        if let Some((entry, should_auto_focus)) =
            self.state.register_project_from_path(Path::new(&cand))
        {
            if should_auto_focus {
                let target_root = PathBuf::from(&entry.root_path);
                let current = self.state.workspace_root();
                let current_canon = current.canonicalize().unwrap_or(current);
                let target_canon = target_root.canonicalize().unwrap_or(target_root.clone());
                if current_canon != target_canon {
                    let _ = crate::hub::hot_swap_workspace(self.state.clone(), target_root).await;
                }
            }
        }
    }

    async fn maybe_register_project_from_context(
        &self,
        ctx: &RequestContext<RoleServer>,
        arg_abs_path: Option<&str>,
    ) {
        let (_agent, header_cwd) = Self::extract_headers(ctx);
        let roots_cwd = self.roots_cwd.read().await.clone();
        self.maybe_register_project_from_candidates(
            header_cwd.as_deref(),
            roots_cwd.as_deref(),
            arg_abs_path,
        )
        .await;
    }

    #[allow(deprecated)]
    fn spawn_roots_sync(&self, peer: Peer<RoleServer>, header_cwd: Option<String>) {
        let supports_roots = peer
            .peer_info()
            .is_some_and(|info| info.capabilities.roots.is_some());
        if !supports_roots {
            return;
        }
        let server = self.clone();
        tokio::spawn(async move {
            let Ok(Ok(res)) = tokio::time::timeout(Duration::from_secs(2), peer.list_roots()).await
            else {
                return;
            };
            let decoded = res
                .roots
                .iter()
                .find_map(|r| decode_file_uri(&r.uri));
            if let Some(ref root_path) = decoded {
                *server.roots_cwd.write().await = Some(root_path.clone());
                server
                    .maybe_register_project_from_candidates(
                        header_cwd.as_deref(),
                        Some(root_path.as_str()),
                        None,
                    )
                    .await;
            }
        });
    }

    fn resolve_agent_id(
        &self,
        ctx: &RequestContext<RoleServer>,
        client_info_override: Option<&Implementation>,
    ) -> String {
        let (header_agent, _) = Self::extract_headers(ctx);
        let peer_client_info = client_info_override
            .cloned()
            .or_else(|| ctx.client_info());
        let client_name = peer_client_info
            .as_ref()
            .map(|c| c.name.trim().to_string())
            .filter(|s| !s.is_empty());

        header_agent
            .or_else(|| {
                self.default_agent_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
            })
            .or(client_name)
            .unwrap_or_else(|| "mcp-agent".to_string())
    }

    fn ensure_agent_session(
        &self,
        ctx: &RequestContext<RoleServer>,
        client_info_override: Option<&Implementation>,
    ) -> AgentSession {
        let (header_agent, header_cwd) = Self::extract_headers(ctx);
        let peer_client_info = client_info_override
            .cloned()
            .or_else(|| ctx.client_info());
        let client_name = peer_client_info
            .as_ref()
            .map(|c| c.name.trim().to_string())
            .filter(|s| !s.is_empty());

        let agent_id = self.resolve_agent_id(ctx, client_info_override);

        let agent_name = header_agent
            .or_else(|| self.default_agent_id.clone())
            .or_else(|| {
                peer_client_info
                    .as_ref()
                    .and_then(|c| c.title.clone())
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| client_name.clone())
            .unwrap_or_else(|| agent_id.clone());

        let existing_status = self
            .state
            .agents
            .get(&agent_id)
            .map(|a| a.status)
            .unwrap_or(AgentStatus::Idle);
        let next_status = if client_info_override.is_none() && existing_status == AgentStatus::Idle {
            AgentStatus::Reading
        } else {
            existing_status
        };

        self.state.upsert_agent(
            agent_id,
            Some(agent_name),
            header_cwd,
            client_name,
            next_status,
            None,
            None,
        )
    }

    fn maybe_inject_unread_board_mentions(
        &self,
        tool_name: &str,
        agent_id: &str,
        response: &mut CallToolResponse,
    ) {
        if matches!(tool_name, "pine_board_read" | "pine_board_post") {
            return;
        }
        let CallToolResponse::Complete(result) = response else {
            return;
        };
        if result.is_error == Some(true) {
            return;
        }
        let unread = self.state.unread_board_mentions(agent_id, 5);
        if unread.is_empty() {
            return;
        }
        let mentions_json: Vec<serde_json::Value> = unread
            .into_iter()
            .map(|m| {
                let mut content: String = m.content.chars().take(160).collect();
                if m.content.chars().count() > 160 {
                    content.push('…');
                }
                let mut entry = serde_json::json!({
                    "id": m.id,
                    "from": m.from_agent,
                    "content": content,
                });
                if let Some(path) = m.related_path {
                    if let Some(obj) = entry.as_object_mut() {
                        obj.insert("related_path".to_string(), serde_json::Value::String(path));
                    }
                }
                entry
            })
            .collect();
        let hint = "You have unread @mentions on the Pineburst Board. Call pine_board_read to acknowledge and pine_board_post to reply.";

        let mut merged = false;
        if let Some(ContentBlock::Text(text_block)) = result.content.first_mut() {
            if let Ok(serde_json::Value::Object(mut obj)) =
                serde_json::from_str::<serde_json::Value>(&text_block.text)
            {
                obj.insert(
                    "unread_board_mentions".to_string(),
                    serde_json::Value::Array(mentions_json.clone()),
                );
                obj.insert(
                    "board_hint".to_string(),
                    serde_json::Value::String(hint.to_string()),
                );
                if let Ok(serialized) = serde_json::to_string(&obj) {
                    text_block.text = serialized;
                    merged = true;
                }
            }
        }
        if let Some(serde_json::Value::Object(ref mut obj)) = result.structured_content {
            obj.insert(
                "unread_board_mentions".to_string(),
                serde_json::Value::Array(mentions_json.clone()),
            );
            obj.insert(
                "board_hint".to_string(),
                serde_json::Value::String(hint.to_string()),
            );
        }
        if !merged {
            if let Ok(block) = ContentBlock::json(serde_json::json!({
                "unread_board_mentions": mentions_json,
                "board_hint": hint,
            })) {
                result.content.push(block);
            }
        }
    }

    fn collect_ui_resources(&self) -> Vec<Resource> {
        let mut seen = HashSet::new();
        let mut resources = Vec::new();

        let mut push_resource = |uri: String, title: String, desc: String| {
            if seen.insert(uri.clone()) {
                resources.push(
                    Resource::new(uri, title)
                        .with_description(desc)
                        .with_mime_type(MCP_APP_MIME_TYPE),
                );
            }
        };

        for entry in self.state.widgets.iter() {
            let widget = entry.value();
            if let Some(uri) = &widget.ui_uri {
                push_resource(
                    uri.clone(),
                    widget.title.clone(),
                    format!("Pineburst MCP App UI for widget {}", widget.widget_id),
                );
            }
            for comp in &widget.components {
                if let BurstComponent::UiResource { uri, .. } = comp {
                    push_resource(
                        uri.clone(),
                        widget.title.clone(),
                        format!("Pineburst MCP App UI component in widget {}", widget.widget_id),
                    );
                }
            }
        }

        let cfg = self.state.config.read().expect("config lock poisoned");
        for preset in &cfg.presets {
            if let Some(uri) = &preset.ui_uri {
                push_resource(
                    uri.clone(),
                    preset.title.clone(),
                    format!("Pineburst preset UI for {}", preset.name),
                );
            }
            for comp in &preset.components {
                if let BurstComponent::UiResource { uri, .. } = comp {
                    push_resource(
                        uri.clone(),
                        preset.title.clone(),
                        format!("Pineburst preset UI component for {}", preset.name),
                    );
                }
            }
        }

        resources
    }

    fn find_ui_resource_html(&self, target_uri: &str) -> Option<String> {
        for entry in self.state.widgets.iter() {
            let widget = entry.value();
            if widget.ui_uri.as_deref() == Some(target_uri) {
                if let Some(html) = &widget.ui_html {
                    return Some(html.clone());
                }
            }
            for comp in &widget.components {
                if let BurstComponent::UiResource { uri, html, .. } = comp {
                    if uri == target_uri {
                        if let Some(html) = html {
                            return Some(html.clone());
                        }
                        if let Some(html) = &widget.ui_html {
                            return Some(html.clone());
                        }
                    }
                }
            }
        }

        let cfg = self.state.config.read().expect("config lock poisoned");
        for preset in &cfg.presets {
            if preset.ui_uri.as_deref() == Some(target_uri) {
                if let Some(html) = &preset.ui_html {
                    return Some(html.clone());
                }
            }
            for comp in &preset.components {
                if let BurstComponent::UiResource { uri, html, .. } = comp {
                    if uri == target_uri {
                        if let Some(html) = html {
                            return Some(html.clone());
                        }
                        if let Some(html) = &preset.ui_html {
                            return Some(html.clone());
                        }
                    }
                }
            }
        }

        None
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EnsureBranchInput {
    #[serde(default)]
    pub branch_name: Option<String>,
    #[serde(default)]
    pub task: Option<String>,
}

#[tool_router]
impl PineburstMcpServer {
    #[tool(
        name = "pine_open",
        description = "Open a file and line range in Pineburst's read-only code viewer with optional title, inline note, and focus."
    )]
    async fn pine_open(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineOpenParams>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);
        self.maybe_register_project_from_context(&ctx, Some(&params.path))
            .await;
        crate::hub::ensure_file_baseline_for_agent(&self.state, Some(&agent.id), &params.path);

        let start = params.start_line.max(1);
        let end = params.end_line.unwrap_or(start).max(start);
        let focus = params.focus.unwrap_or(true);

        let loc = self.state.record_open(
            &agent.id,
            params.path,
            start,
            end,
            params.title,
            params.note,
            focus,
        );

        if let Some(note_text) = loc.note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let dedupe_key = format!("code_note:{}:{}:{}", agent.id, loc.path, loc.start_line);
            if self.state.should_auto_post_board(Some(&dedupe_key), 30) {
                let header = match loc.title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    Some(title) => format!("{title}: {note_text}"),
                    None => note_text.to_string(),
                };
                let summary: String = header.chars().take(240).collect();
                let line_ref = if loc.start_line == loc.end_line {
                    format!("{}:{}", loc.path, loc.start_line)
                } else {
                    format!("{}:{}-{}", loc.path, loc.start_line, loc.end_line)
                };
                self.state.post_board_message_with_meta(
                    &agent.id,
                    None,
                    format!("{summary}\n{line_ref}"),
                    Some(loc.path.clone()),
                    Some(serde_json::json!({
                        "kind": "code_note",
                        "path": loc.path,
                        "start_line": loc.start_line,
                        "end_line": loc.end_line,
                        "title": loc.title,
                    })),
                );
            }
        }

        let content = ContentBlock::json(serde_json::json!({
            "ok": true,
            "agent_id": loc.agent_id,
            "path": loc.path,
            "start_line": loc.start_line,
            "end_line": loc.end_line,
            "focus": focus,
            "opened_at": loc.opened_at,
        }))?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_graph",
        description = "Inspect references and call relationships around a symbol and render the interactive Branch graph canvas (optionally including linked doc/research nodes)."
    )]
    async fn pine_graph(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineGraphParams>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);
        self.maybe_register_project_from_context(&ctx, Some(&params.path))
            .await;
        self.state.record_agent_activity(
            &agent.id,
            AgentStatus::Reading,
            TrajectoryKind::Read,
            &params.path,
            1,
            1,
            Some(params.symbol_name.clone()),
            None,
        );
        let depth = params.depth.unwrap_or(1);
        let include_docs = params.include_docs.unwrap_or(false);

        match crate::branch::build_branch_graph_with_docs(
            self.state.clone(),
            params.path,
            params.symbol_name,
            depth,
            include_docs,
        )
        .await
        {
            Ok(graph) => {
                self.state.set_branch(graph.clone());
                let content = ContentBlock::json(serde_json::json!({
                    "ok": true,
                    "root_symbol": graph.root_symbol,
                    "path": graph.path,
                    "depth": graph.depth,
                    "source": graph.source,
                    "node_count": graph.nodes.len(),
                    "edge_count": graph.edges.len(),
                    "nodes": graph.nodes,
                    "edges": graph.edges,
                }))?;
                Ok(CallToolResult::success(vec![content]))
            }
            Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        }
    }

    #[tool(
        name = "pine_semantic_graph",
        description = "Read the Semantic Tree Graph: a hierarchical natural-language map of the codebase (L3 areas → L2 feature blocks → L1 behavior units) with rolled-up call arrows and @path:start-end evidence on every node. Read the big picture (default L3+L2) first, then pass focus_node_id to drill into one node's children and evidence instead of opening raw files."
    )]
    async fn pine_semantic_graph(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineSemanticGraphParams>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);
        let query = crate::branch::semantic::SemanticViewQuery {
            scope: params.scope.clone(),
            level: Some(params.max_level.unwrap_or(crate::models::SemanticLevel::L2)),
            focus: params.focus_node_id.clone(),
            include_stale: params.include_stale,
        };
        let cached = match crate::branch::semantic::get_view(&self.state, &query, true) {
            Ok(v) => v,
            Err(err) => return Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        };
        let graph = match cached {
            Some(g) if !params.refresh.unwrap_or(false) => g,
            _ => {
                // Missing cache → fast static skeleton (no LLM); explicit refresh → full build.
                let summarize = params.refresh.unwrap_or(false);
                let req = crate::branch::semantic::SemanticBuildRequest {
                    scope: params.scope.clone(),
                    summarize: Some(summarize),
                    ..Default::default()
                };
                if let Err(err) = crate::branch::semantic::build_semantic_graph(self.state.clone(), req).await {
                    return Ok(CallToolResult::error(vec![ContentBlock::text(err)]));
                }
                match crate::branch::semantic::get_view(&self.state, &query, true) {
                    Ok(Some(g)) => g,
                    Ok(None) => return Ok(CallToolResult::error(vec![ContentBlock::text("Semantic graph build produced no cache")])),
                    Err(err) => return Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
                }
            }
        };
        if let Some(ev) = params
            .focus_node_id
            .as_deref()
            .and_then(|f| graph.nodes.iter().find(|n| n.id == f))
            .and_then(|n| n.evidence.first())
        {
            self.state.record_agent_activity(
                &agent.id,
                AgentStatus::Reading,
                TrajectoryKind::Read,
                &ev.path,
                ev.start_line,
                ev.end_line,
                Some("Semantic Graph".to_string()),
                None,
            );
        }
        let stale = graph.nodes.iter().filter(|n| n.is_stale).count();
        let hint = if graph.summarizer == "heuristic" {
            "Labels are static heuristics (no summarizer worker). Delegate mode: read the evidence of L1/L2 nodes and save specific verb+object labels via pine_semantic_graph_save_labels."
        } else if stale > 0 {
            "Some nodes are stale (code changed since summary); call again with refresh: true to re-summarize them."
        } else {
            "Drill down with focus_node_id, then open evidence with pine_open."
        };
        let content = ContentBlock::json(serde_json::json!({
            "ok": true,
            "scope": graph.scope,
            "summarizer": graph.summarizer,
            "generated_at": graph.generated_at,
            "node_count": graph.nodes.len(),
            "edge_count": graph.edges.len(),
            "stale_count": stale,
            "hint": hint,
            "nodes": graph.nodes,
            "edges": graph.edges,
            "utilities": graph.utilities,
        }))?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_semantic_graph_save_labels",
        description = "Delegate mode (bring-your-own-agent): save natural-language labels/summaries you wrote for Semantic Tree Graph nodes (and optional roll-up edge labels) into the cache. Labels must be specific verb+object phrases (≤15 chars) revealing input, state change or output; vague labels like 'misc'/'core logic' are rejected."
    )]
    async fn pine_semantic_graph_save_labels(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineSemanticSaveLabelsParams>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        let req = crate::branch::semantic::SaveLabelsRequest {
            scope: params.scope,
            labels: params.labels,
            edge_labels: params.edge_labels,
        };
        match crate::branch::semantic::save_external_labels(&self.state, req) {
            Ok(res) => {
                let content = ContentBlock::json(serde_json::json!({
                    "ok": true,
                    "scope": res.scope,
                    "applied": res.applied,
                    "rejected": res.rejected,
                    "summarizer": res.graph.summarizer,
                }))?;
                Ok(CallToolResult::success(vec![content]))
            }
            Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        }
    }

    #[tool(
        name = "pine_burst",
        description = "Create or update a contextual Burst UI widget (declarative buttons/inputs/selects or MCP Apps ui:// HTML) in Pineburst's right panel."
    )]
    async fn pine_burst(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineBurstParams>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);

        let mut ui_uri = params.ui_uri;
        let mut ui_html = params.ui_html;
        for comp in &params.components {
            if let BurstComponent::UiResource { uri, html, .. } = comp {
                if ui_uri.is_none() {
                    ui_uri = Some(uri.clone());
                }
                if ui_html.is_none() {
                    if let Some(h) = html {
                        ui_html = Some(h.clone());
                    }
                }
            }
        }

        let (stored_widget_id, agent_id, agent_name) = match params.scope {
            BurstScope::Agent => {
                let prefix = format!("{}::", agent.id);
                let wid = if params.widget_id.starts_with(&prefix) {
                    params.widget_id
                } else {
                    format!("{prefix}{}", params.widget_id)
                };
                (wid, Some(agent.id.clone()), Some(agent.name.clone()))
            }
            BurstScope::Global => (params.widget_id, None, None),
        };

        let kind = params.kind.unwrap_or_default();
        let widget = BurstWidget {
            widget_id: stored_widget_id,
            scope: params.scope,
            agent_id,
            agent_name,
            title: params.title,
            components: params.components,
            ui_uri,
            ui_html,
            kind,
            updated_at: chrono::Utc::now(),
        };

        self.state.upsert_burst(widget.clone());
        if kind == BurstWidgetKind::Lever {
            if let Err(err) = crate::config::upsert_lever_preset(&self.state, &widget) {
                return Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                    "failed to persist lever widget: {err}"
                ))]));
            }
        }

        let content = ContentBlock::json(serde_json::json!({
            "ok": true,
            "widget_id": widget.widget_id,
            "scope": widget.scope,
            "agent_id": widget.agent_id,
            "title": widget.title,
            "kind": widget.kind,
            "component_count": widget.components.len(),
            "ui_uri": widget.ui_uri,
        }))?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_clear_burst",
        description = "Remove an active Burst widget by its widget_id."
    )]
    async fn pine_clear_burst(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineClearBurstParams>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);
        let namespaced = format!("{}::{}", agent.id, params.widget_id);

        let (cleared_id, removed) = if self.state.clear_burst(&namespaced) {
            (namespaced, true)
        } else {
            let removed = self.state.clear_burst(&params.widget_id);
            (params.widget_id, removed)
        };

        let content = ContentBlock::json(serde_json::json!({
            "ok": true,
            "widget_id": cleared_id,
            "removed": removed,
        }))?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_review_pull",
        description = "Pull open inline review comments for the current workspace, optionally filtered by path or job."
    )]
    async fn pine_review_pull(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(query): Parameters<ReviewQuery>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);
        if let Some(ref p) = query.path {
            self.state.record_agent_activity(
                &agent.id,
                AgentStatus::Reading,
                TrajectoryKind::Read,
                p,
                1,
                1,
                Some("Review pull".to_string()),
                None,
            );
        }
        match crate::reviews::list(&self.state, query) {
            Ok(items) => Ok(CallToolResult::success(vec![ContentBlock::json(items)?])),
            Err(error) => Ok(CallToolResult::error(vec![ContentBlock::text(error)])),
        }
    }

    #[tool(
        name = "pine_review_resolve",
        description = "Resolve review comments by ID after applying the requested feedback."
    )]
    async fn pine_review_resolve(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(request): Parameters<ResolveReviewsRequest>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);
        match crate::reviews::resolve(
            &self.state,
            &request.ids,
            &agent.id,
            request.note.as_deref(),
        ) {
            Ok(items) => {
                if !items.is_empty() && self.state.should_auto_post_board(None, 0) {
                    let mut paths: Vec<String> = Vec::new();
                    for item in &items {
                        if !paths.contains(&item.path) {
                            paths.push(item.path.clone());
                        }
                    }
                    let note_summary = request
                        .note
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|n| {
                            let s: String = n.chars().take(120).collect();
                            format!(" — {s}")
                        })
                        .unwrap_or_default();
                    let content = format!(
                        "Resolved {} review comment(s) ({}){}",
                        items.len(),
                        paths.join(", "),
                        note_summary
                    );
                    self.state.post_board_message_with_meta(
                        &agent.id,
                        None,
                        content,
                        paths.first().cloned(),
                        Some(serde_json::json!({
                            "kind": "review_resolved",
                            "count": items.len(),
                            "paths": paths,
                            "note": request.note,
                        })),
                    );
                }
                Ok(CallToolResult::success(vec![ContentBlock::json(items)?]))
            }
            Err(error) => Ok(CallToolResult::error(vec![ContentBlock::text(error)])),
        }
    }

    #[tool(
        name = "pine_board_post",
        description = "Keep posts concise (1-3 lines: outcome, verification status, next action). Reference files via related_path or pine_open instead of pasting long logs or code blocks. Post a collaboration message to Pineburst's shared multi-agent message board, optionally targeting an agent and referencing a file path."
    )]
    async fn pine_board_post(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineBoardPostParams>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);
        if params.content.trim().is_empty() {
            return Ok(CallToolResult::error(vec![ContentBlock::text(
                "Board message content cannot be empty",
            )]));
        }
        if let Some(ref rel) = params.related_path {
            self.state.record_agent_activity(
                &agent.id,
                agent.status,
                TrajectoryKind::Open,
                rel,
                1,
                1,
                Some("Board post".to_string()),
                None,
            );
        }
        let msg = self.state.post_board_message(
            &agent.id,
            params.to_agent,
            params.content,
            params.related_path,
        );
        crate::worker_pool::dispatch_board_mentions(self.state.clone(), &msg);
        let content = ContentBlock::json(serde_json::json!({
            "ok": true,
            "message": msg,
        }))?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_board_read",
        description = "Read messages from Pineburst's shared multi-agent message board, optionally filtering by since_id or mention_only."
    )]
    async fn pine_board_read(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineBoardReadParams>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);
        let messages = self.state.read_board_messages(
            Some(&agent.id),
            params.since_id,
            params.mention_only.unwrap_or(false),
        );
        let max_id = messages
            .iter()
            .map(|m| m.id)
            .max()
            .unwrap_or_else(|| self.state.latest_board_id());
        self.state.mark_board_read(&agent.id, max_id);
        let content = ContentBlock::json(serde_json::json!({
            "ok": true,
            "agent_id": agent.id,
            "count": messages.len(),
            "messages": messages,
        }))?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_list_workers",
        description = "List Standby Workers configured in Pineburst's worker pool, including pool enabled status, worker statuses, roles, and runners."
    )]
    async fn pine_list_workers(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineListWorkersParams>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        let include_disabled = params.include_disabled.unwrap_or(true);
        let default_verify_cmd = self.state.worker_pool_snapshot().default_verify_cmd;
        let (pool_enabled, workers) =
            crate::worker_pool::list_workers(&self.state, include_disabled);
        let content = ContentBlock::json(serde_json::json!({
            "ok": true,
            "pool_enabled": pool_enabled,
            "default_verify_cmd": default_verify_cmd,
            "count": workers.len(),
            "workers": workers,
        }))?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_register_worker",
        description = "Register or update a Standby Worker in .pineburst.json and the live worker pool."
    )]
    async fn pine_register_worker(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineRegisterWorkerParams>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        let cfg = WorkerConfig {
            id: params.id.unwrap_or_default(),
            display_name: params.display_name,
            role: params.role,
            fruit_icon: params.fruit_icon,
            enabled: params.enabled.unwrap_or(true),
            auto_worktree: params.auto_worktree.unwrap_or(false),
            fallback_worker_id: params.fallback_worker_id,
            tier: params.tier.unwrap_or_default(),
            model_family: params.model_family,
            verify_cmd: params.verify_cmd,
            max_verify_retries: params.max_verify_retries.unwrap_or(0),
            max_diff_lines: params.max_diff_lines,
            runner: params.runner,
        };
        match crate::worker_pool::register_worker(&self.state, cfg) {
            Ok(worker) => {
                let content = ContentBlock::json(serde_json::json!({
                    "ok": true,
                    "worker": worker,
                }))?;
                Ok(CallToolResult::success(vec![content]))
            }
            Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        }
    }

    #[tool(
        name = "pine_remove_worker",
        description = "Remove a Standby Worker from .pineburst.json and the live worker pool."
    )]
    async fn pine_remove_worker(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineRemoveWorkerParams>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        match crate::worker_pool::remove_worker(&self.state, &params.id) {
            Ok(removed) => {
                let content = ContentBlock::json(serde_json::json!({
                    "ok": true,
                    "id": params.id,
                    "removed": removed,
                }))?;
                Ok(CallToolResult::success(vec![content]))
            }
            Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        }
    }

    #[tool(
        name = "pine_toggle_worker",
        description = "Enable or disable a specific Standby Worker (by id) or the master worker pool switch (when id is omitted)."
    )]
    async fn pine_toggle_worker(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineToggleWorkerParams>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        match crate::worker_pool::toggle_worker(&self.state, params.id.as_deref(), params.enabled)
        {
            Ok(snapshot) => {
                let content = ContentBlock::json(serde_json::json!({
                    "ok": true,
                    "worker_pool": snapshot,
                }))?;
                Ok(CallToolResult::success(vec![content]))
            }
            Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        }
    }

    #[tool(
        name = "pine_dispatch_worker",
        description = "Wake and dispatch a task to a Standby Worker. Omit worker_id or pass 'auto', 'fast', 'standard', 'heavy', 'reviewer', or 'breaker' to auto-route to the best Standby worker. Defaults wait_for_result=true."
    )]
    async fn pine_dispatch_worker(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineDispatchWorkerParams>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);
        let worker_selector = params
            .worker_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("auto")
            .to_string();
        if let Some(ref rel) = params.related_path {
            self.state.record_agent_activity(
                &agent.id,
                AgentStatus::Editing,
                TrajectoryKind::Open,
                rel,
                1,
                1,
                Some(format!("Dispatch → {worker_selector}")),
                None,
            );
        }
        let req = DispatchWorkerRequest {
            worker_id: worker_selector,
            task: params.task,
            related_path: params.related_path,
            wait_for_result: Some(params.wait_for_result.unwrap_or(true)),
            requested_by: Some(agent.id),
            verify_cmd: params.verify_cmd,
            acceptance_criteria: params.acceptance_criteria,
            ..Default::default()
        };
        match crate::worker_pool::dispatch_worker(self.state.clone(), req).await {
            Ok(resp) => {
                let mut val = serde_json::to_value(&resp).unwrap_or_else(|_| serde_json::json!({}));
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("ok".to_string(), serde_json::Value::Bool(true));
                }
                let content = ContentBlock::json(val)?;
                Ok(CallToolResult::success(vec![content]))
            }
            Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        }
    }

    #[tool(
        name = "pine_worktree_preflight",
        description = "Inspect worktree changes and conflicts without changing branches or working files."
    )]
    async fn pine_worktree_preflight(
        &self,
        Parameters(params): Parameters<WorktreePreflightRequest>,
    ) -> Result<CallToolResult, McpError> {
        worktree_tool_result(worktree::preflight_worktree(self.state.clone(), params).await)
    }

    #[tool(
        name = "pine_worktree_land",
        description = "Land worker changes after explicit user approval. Requires confirmed: true."
    )]
    async fn pine_worktree_land(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<ConfirmedWorktreeLand>,
    ) -> Result<CallToolResult, McpError> {
        if !params.confirmed {
            return Ok(worktree_confirmation_required());
        }
        if let Some(parts) = ctx.extensions.get::<axum::http::request::Parts>() {
            if crate::hub::authorize_landing_origin(&parts.headers).is_err() {
                return Ok(CallToolResult::error(vec![ContentBlock::text(
                    "Worktree mutations require a local origin",
                )]));
            }
        }
        worktree_tool_result(worktree::land_worktree(self.state.clone(), params.request).await)
    }

    #[tool(
        name = "pine_worktree_discard",
        description = "Discard worker changes after explicit user approval. Requires confirmed: true."
    )]
    async fn pine_worktree_discard(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<ConfirmedWorktreeDiscard>,
    ) -> Result<CallToolResult, McpError> {
        if !params.confirmed {
            return Ok(worktree_confirmation_required());
        }
        if let Some(parts) = ctx.extensions.get::<axum::http::request::Parts>() {
            if crate::hub::authorize_landing_origin(&parts.headers).is_err() {
                return Ok(CallToolResult::error(vec![ContentBlock::text(
                    "Worktree mutations require a local origin",
                )]));
            }
        }
        worktree_tool_result(worktree::discard_worktree(self.state.clone(), params.request).await)
    }

    #[tool(
        name = "pine_worker_status",
        description = "Check the status, changed files, and output summary of a dispatched worker job by job_id."
    )]
    async fn pine_worker_status(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineWorkerStatusParams>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        match self.state.worker_jobs.get(&params.job_id) {
            Some(job) => {
                let content = ContentBlock::json(serde_json::json!({
                    "ok": true,
                    "job": job.value(),
                }))?;
                Ok(CallToolResult::success(vec![content]))
            }
            None => Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                "worker job not found: {}",
                params.job_id
            ))])),
        }
    }

    #[tool(
        name = "pine_run_lever",
        description = "Execute a registered Verification Lever button command, streaming live output to Stream and returning exit_code, passed, stdout, stderr, and duration_ms."
    )]
    async fn pine_run_lever(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineRunLeverParams>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        let req = RunLeverRequest {
            widget_id: params.widget_id,
            button_id: params.button_id,
            inputs: params.inputs,
            confirmed: params.confirmed,
            skip_board_post: None,
        };
        match crate::worker_pool::run_lever(self.state.clone(), req).await {
            Ok(resp) => {
                let mut val = serde_json::to_value(&resp).unwrap_or_else(|_| serde_json::json!({}));
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("ok".to_string(), serde_json::Value::Bool(true));
                }
                let content = ContentBlock::json(val)?;
                Ok(CallToolResult::success(vec![content]))
            }
            Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        }
    }

    #[tool(
        name = "pine_catalog",
        description = "Query the live Pineburst workspace catalog (files, headers, links, symbols, top_dirs, architecture tags, and optional active research docs)."
    )]
    async fn pine_catalog(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineCatalogParams>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        self.maybe_register_project_from_context(&ctx, None).await;

        let st = self.state.clone();
        let snap = tokio::task::spawn_blocking(move || {
            let existing = st.catalog.read().expect("catalog lock poisoned").clone();
            match existing {
                Some(s) => s,
                None => crate::librarian::build_catalog(&st),
            }
        })
        .await
        .map_err(|e| McpError::internal_error(format!("catalog task failed: {e}"), None))?;

        let include_docs = params.include_docs.unwrap_or(true);
        let include_research = params.include_research.unwrap_or(true);
        let query_lower = params
            .query
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_lowercase);
        let scope_norm = params
            .scope
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
            .map(str::to_ascii_lowercase);

        let entries: Vec<_> = snap
            .entries
            .into_iter()
            .filter(|e| include_docs || e.kind != "doc")
            .filter(|e| match scope_norm.as_deref() {
                None => true,
                Some("docs") => e.kind == "doc",
                Some("code") => e.kind != "doc",
                Some(prefix) => e.path.to_ascii_lowercase().starts_with(prefix),
            })
            .filter(|e| match query_lower.as_deref() {
                None => true,
                Some(q) => {
                    e.path.to_ascii_lowercase().contains(q)
                        || e.kind.to_ascii_lowercase().contains(q)
                        || e.headers.iter().any(|h| h.to_ascii_lowercase().contains(q))
                        || e.symbols.iter().any(|s| s.to_ascii_lowercase().contains(q))
                }
            })
            .collect();

        let research = if include_research {
            let st_r = self.state.clone();
            let q_clone = query_lower.clone();
            tokio::task::spawn_blocking(move || {
                let mut docs = crate::librarian::list_research_docs(&st_r, false);
                if let Some(ref q) = q_clone {
                    docs.retain(|d| {
                        d.topic.to_ascii_lowercase().contains(q)
                            || d.slug.to_ascii_lowercase().contains(q)
                            || d.tags.iter().any(|t| t.to_ascii_lowercase().contains(q))
                            || d.decision
                                .as_deref()
                                .is_some_and(|dec| dec.to_ascii_lowercase().contains(q))
                    });
                }
                docs
            })
            .await
            .map_err(|e| McpError::internal_error(format!("research task failed: {e}"), None))?
        } else {
            Vec::new()
        };

        let content = ContentBlock::json(serde_json::json!({
            "ok": true,
            "workspace_root": snap.workspace_root,
            "updated_at": snap.updated_at,
            "total_files": snap.total_files,
            "top_dirs": snap.top_dirs,
            "count": entries.len(),
            "entries": entries,
            "research": research,
        }))?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_brief",
        description = "Build a task-scoped compressed briefing package (file/symbol pointers, doc sections, research memory, excluded_candidates, legacy warnings, canonical_refs, and orchestration hint)."
    )]
    async fn pine_brief(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineBriefParams>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);
        let focus_paths = params.focus_paths.unwrap_or_default();
        let abs_candidate = focus_paths
            .iter()
            .find(|p| Path::new(p).is_absolute())
            .map(String::as_str);
        self.maybe_register_project_from_context(&ctx, abs_candidate)
            .await;

        let pkg = crate::librarian::build_briefing(
            self.state.clone(),
            &params.task,
            &focus_paths,
            params.max_tokens,
            params.summarize.unwrap_or(false),
        )
        .await;

        if let Some(target_path) = focus_paths
            .first()
            .cloned()
            .or_else(|| pkg.pointers.first().map(|p| p.path.clone()))
        {
            self.state.record_agent_activity(
                &agent.id,
                AgentStatus::Reading,
                TrajectoryKind::Read,
                &target_path,
                1,
                1,
                Some("Brief".to_string()),
                None,
            );
        }

        let content = ContentBlock::json(serde_json::json!({
            "ok": true,
            "briefing": pkg,
        }))?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_librarian_audit",
        description = "Run a workspace audit for broken doc links, stale research, debt hotspots, and folder tidy candidates, generating a TidyPlan when moves are proposed."
    )]
    async fn pine_librarian_audit(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineLibrarianAuditParams>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        self.maybe_register_project_from_context(&ctx, Some(&params.target))
            .await;

        let map_scope = |raw: &str| -> String {
            let low = raw.trim().to_ascii_lowercase();
            if low == "folders" {
                "tidy".to_string()
            } else {
                low
            }
        };

        let is_scope_keyword = matches!(
            params.target.trim().to_ascii_lowercase().as_str(),
            "docs" | "folders" | "research" | "debt" | "all" | "full" | "tidy" | "links"
        );
        let (target_arg, scope_arg) = if params.scope.is_none() && is_scope_keyword {
            (None, Some(map_scope(&params.target)))
        } else {
            (
                Some(params.target),
                params.scope.as_deref().map(map_scope),
            )
        };

        let st = self.state.clone();
        let report = tokio::task::spawn_blocking(move || {
            crate::librarian::audit_project(&st, target_arg.as_deref(), scope_arg.as_deref())
        })
        .await
        .map_err(|e| McpError::internal_error(format!("audit task failed: {e}"), None))?;

        let content = ContentBlock::json(serde_json::json!({
            "ok": true,
            "report": report,
        }))?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_librarian_tidy",
        description = "Phase 2 of 2-phase folder tidy: preview with dry_run=true, or execute an approved TidyPlan inside an isolated worktree."
    )]
    async fn pine_librarian_tidy(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineLibrarianTidyParams>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        self.maybe_register_project_from_context(&ctx, None).await;

        let st = self.state.clone();
        let plan_id = params.plan_id;
        let dry_run = params.dry_run.unwrap_or(false);
        let res = tokio::task::spawn_blocking(move || {
            crate::librarian::execute_tidy_plan(&st, &plan_id, dry_run)
        })
        .await
        .map_err(|e| McpError::internal_error(format!("tidy task failed: {e}"), None))?;

        match res {
            Ok(plan) => {
                let content = ContentBlock::json(serde_json::json!({
                    "ok": true,
                    "plan": plan,
                }))?;
                Ok(CallToolResult::success(vec![content]))
            }
            Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        }
    }

    #[tool(
        name = "pine_research_save",
        description = "Persist a structured research decision/investigation note with YAML frontmatter under docs/research/."
    )]
    async fn pine_research_save(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineResearchSaveParams>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        self.maybe_register_project_from_context(&ctx, None).await;

        let req = SaveResearchRequest {
            topic: params.topic,
            slug: None,
            status: Some(ResearchStatus::Active),
            expires_after_days: params.expires_after_days,
            related_paths: params.related_paths.unwrap_or_default(),
            related_deps: params.related_deps.unwrap_or_default(),
            tags: params.tags.unwrap_or_default(),
            decision: params.decision,
            findings: Some(params.findings),
            rejected_options: params.rejected_options,
            open_risks: None,
            sources: params.sources.unwrap_or_default(),
            supersede_existing: None,
            update_existing: None,
        };
        let st = self.state.clone();
        let res = tokio::task::spawn_blocking(move || crate::librarian::save_research_doc(&st, req))
            .await
            .map_err(|e| McpError::internal_error(format!("research save failed: {e}"), None))?;

        match res {
            Ok(doc) => {
                let content = ContentBlock::json(serde_json::json!({
                    "ok": true,
                    "doc": doc,
                }))?;
                Ok(CallToolResult::success(vec![content]))
            }
            Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        }
    }

    #[tool(
        name = "pine_research_list",
        description = "List saved research documents with freshness/staleness indicators and optional query/status filtering."
    )]
    async fn pine_research_list(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineResearchListParams>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        self.maybe_register_project_from_context(&ctx, None).await;

        let status_filter = params
            .status
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_lowercase);
        let include_inactive = status_filter.is_some();
        let include_stale = params.include_stale.unwrap_or(true);
        let query_lower = params
            .query
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_lowercase);

        let st = self.state.clone();
        let docs = tokio::task::spawn_blocking(move || {
            let mut list = crate::librarian::list_research_docs(&st, include_inactive);
            if let Some(ref st_f) = status_filter {
                if st_f != "all" {
                    list.retain(|d| match (st_f.as_str(), d.status) {
                        ("draft", ResearchStatus::Draft) => true,
                        ("active", ResearchStatus::Active) => true,
                        ("superseded", ResearchStatus::Superseded) => true,
                        ("archived", ResearchStatus::Archived) => true,
                        _ => false,
                    });
                }
            }
            if !include_stale {
                list.retain(|d| !d.is_stale);
            }
            if let Some(ref q) = query_lower {
                list.retain(|d| {
                    d.topic.to_ascii_lowercase().contains(q)
                        || d.slug.to_ascii_lowercase().contains(q)
                        || d.tags.iter().any(|t| t.to_ascii_lowercase().contains(q))
                        || d.decision
                            .as_deref()
                            .is_some_and(|dec| dec.to_ascii_lowercase().contains(q))
                        || d.content.to_ascii_lowercase().contains(q)
                });
            }
            list
        })
        .await
        .map_err(|e| McpError::internal_error(format!("research list failed: {e}"), None))?;

        let content = ContentBlock::json(serde_json::json!({
            "ok": true,
            "count": docs.len(),
            "docs": docs,
        }))?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_claim",
        description = "Claim a resource lease (file, dir, port, build, gpu, budget) via the Gatekeeper with conflict and concurrency checks."
    )]
    async fn pine_claim(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineClaimParams>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);
        let abs_hint = params
            .resource
            .strip_prefix("file:")
            .or_else(|| params.resource.strip_prefix("dir:"));
        self.maybe_register_project_from_context(&ctx, abs_hint).await;
        if let Some(file_path) = params.resource.strip_prefix("file:") {
            let (st, tk) = if params.mode == LeaseMode::Read {
                (AgentStatus::Reading, TrajectoryKind::Read)
            } else {
                (AgentStatus::Editing, TrajectoryKind::Edit)
            };
            self.state.record_agent_activity(
                &agent.id,
                st,
                tk,
                file_path,
                1,
                1,
                Some("Claim lease".to_string()),
                None,
            );
        }

        let resp = crate::gatekeeper::claim_resource(
            &self.state,
            ClaimRequest {
                agent_id: Some(agent.id),
                resource: params.resource,
                mode: params.mode,
                ttl_sec: params.ttl_sec,
                reason: params.reason,
            },
        );
        let mut val = serde_json::to_value(&resp).unwrap_or_else(|_| serde_json::json!({}));
        if let Some(obj) = val.as_object_mut() {
            obj.insert("ok".to_string(), serde_json::Value::Bool(true));
        }
        let content = ContentBlock::json(val)?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_release",
        description = "Release one or all resource leases held by this agent."
    )]
    async fn pine_release(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineReleaseParams>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);
        self.maybe_register_project_from_context(&ctx, None).await;

        let released = crate::gatekeeper::release_resource(
            &self.state,
            params.lease_id.as_deref(),
            Some(&agent.id),
            params.resource.as_deref(),
        );
        let content = ContentBlock::json(serde_json::json!({
            "ok": true,
            "agent_id": agent.id,
            "released": released,
        }))?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_resources",
        description = "List active Gatekeeper resource leases (optionally filtered by prefix)."
    )]
    async fn pine_resources(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineResourcesParams>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        self.maybe_register_project_from_context(&ctx, None).await;

        let prefix = params
            .prefix
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let mut leases = crate::gatekeeper::list_resources(&self.state);
        if let Some(pref) = prefix {
            leases.retain(|l| l.resource.starts_with(pref));
        }

        let content = ContentBlock::json(serde_json::json!({
            "ok": true,
            "count": leases.len(),
            "leases": leases,
        }))?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_proactive_status",
        description = "Inspect the current Proactive Companion status, snooze state, muted triggers, hourly rate limit, and recent prompts."
    )]
    async fn pine_proactive_status(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        self.maybe_register_project_from_context(&ctx, None).await;

        let st = crate::proactive::status(&self.state);
        let content = ContentBlock::json(serde_json::json!({
            "ok": true,
            "status": st,
        }))?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_ensure_branch",
        description = "Ensure the workspace is on a feature branch (creates and switches to a new branch from main/master if git.auto_branch is enabled or when requested)."
    )]
    async fn pine_ensure_branch(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(args): Parameters<EnsureBranchInput>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);
        self.maybe_register_project_from_context(&ctx, None).await;

        let root = self.state.workspace_root();
        let git_cfg = self.state.config.read().unwrap().git.clone();
        let result = crate::worktree::ensure_feature_branch(
            &root,
            &git_cfg,
            args.branch_name.as_deref(),
            args.task.as_deref(),
        )
        .map_err(|e| McpError::internal_error(e, None))?;

        if (result.created || result.switched) && self.state.should_auto_post_board(None, 0) {
            let content = format!(
                "Switched to branch {} (from {})",
                result.branch, result.base_branch
            );
            self.state.post_board_message_with_meta(
                &agent.id,
                None,
                content,
                None,
                Some(serde_json::json!({
                    "kind": "branch_switched",
                    "branch": result.branch,
                    "base_branch": result.base_branch,
                    "created": result.created,
                    "switched": result.switched,
                })),
            );
        }

        let content = ContentBlock::json(serde_json::json!({
            "ok": true,
            "branch": result.branch,
            "base_branch": result.base_branch,
            "created": result.created,
            "switched": result.switched,
            "message": result.message,
        }))?;
        Ok(CallToolResult::success(vec![content]))
    }

    #[tool(
        name = "pine_race_dispatch",
        description = "Best-of-N Agent Race: dispatch the same goal in parallel across 2-3 Standby Workers (auto-selecting diverse model families if worker_ids is empty) and return a comparative scorecard (verify, Breaker survival, blast radius, arch guard, duration, estimated cost)."
    )]
    async fn pine_race_dispatch(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<RaceDispatchRequest>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);
        if let Some(ref rel) = params.related_path {
            self.state.record_agent_activity(
                &agent.id,
                AgentStatus::Editing,
                TrajectoryKind::Open,
                rel,
                1,
                1,
                Some("Best-of-N Race".to_string()),
                None,
            );
        }
        match crate::worker_pool::dispatch_race(self.state.clone(), params).await {
            Ok(session) => {
                let content = ContentBlock::json(serde_json::json!({
                    "ok": true,
                    "race": session,
                }))?;
                Ok(CallToolResult::success(vec![content]))
            }
            Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        }
    }

    #[tool(
        name = "pine_adversarial_verify",
        description = "Cross-Model Adversarial Gate (Builder vs. Breaker): spawn a Breaker worker from a different model family to attack a worktree diff (seeking failing tests, security bugs, edge cases) and award Battle-Tested ✓ if it survives."
    )]
    async fn pine_adversarial_verify(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<AdversarialVerifyRequest>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        match crate::worker_pool::run_adversarial_gate(self.state.clone(), params).await {
            Ok(result) => {
                let content = ContentBlock::json(serde_json::json!({
                    "ok": true,
                    "result": result,
                }))?;
                Ok(CallToolResult::success(vec![content]))
            }
            Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        }
    }

    #[tool(
        name = "pine_decision_card",
        description = "10-Second Executive Review: summarize a worktree or job diff into Top 3 Irreversible Decisions + Behavioral Proof JSON (verify run, Breaker status, Architecture Guard, Blast Radius)."
    )]
    async fn pine_decision_card(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<DecisionCardRequest>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        match crate::reviews::build_decision_summary(&self.state, &params) {
            Ok(summary) => {
                let content = ContentBlock::json(serde_json::json!({
                    "ok": true,
                    "decision_card": summary,
                }))?;
                Ok(CallToolResult::success(vec![content]))
            }
            Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        }
    }

    #[tool(
        name = "pine_taste_compile",
        description = "Taste & Memory Compiler: mine recent inline reviews, direct edits, race winner selections, and destructive command rejections to propose reusable team (.pineburst/taste.yaml) and personal (~/.pineburst/global-taste.yaml) rules."
    )]
    async fn pine_taste_compile(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineTasteCompileParams>,
    ) -> Result<CallToolResult, McpError> {
        let _agent = self.ensure_agent_session(&ctx, None);
        match crate::taste_compiler::compile_taste_rules(&self.state, params.min_occurrences) {
            Ok(report) => {
                let content = ContentBlock::json(serde_json::json!({
                    "ok": true,
                    "report": report,
                }))?;
                Ok(CallToolResult::success(vec![content]))
            }
            Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        }
    }

    #[tool(
        name = "pine_orchestrate_run",
        description = "Core Orchestration Engine: run a goal end-to-end through Orient -> Plan (playbook) -> Execute (Standby workers in isolated worktrees, single/parallel/race) -> Verify (levers + verify_cmd) -> Escalate (fast->standard->heavy with failure log + diff) -> Adversarial -> Decision. Stops at ready_to_land / awaiting_approval and NEVER lands or discards. With 0 workers it returns an agent_handoff plan. Use this first for non-trivial multi-file work."
    )]
    async fn pine_orchestrate_run(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(params): Parameters<PineOrchestrateRunParams>,
    ) -> Result<CallToolResult, McpError> {
        let agent = self.ensure_agent_session(&ctx, None);
        let req = crate::models::OrchestrationRunRequest {
            goal: params.goal,
            task_type: params.task_type,
            mode: params.mode,
            subtasks: params.subtasks,
            focus_paths: params.focus_paths,
            verify_cmd: params.verify_cmd,
            acceptance_criteria: params.acceptance_criteria,
            wait_for_result: Some(params.wait_for_result.unwrap_or(true)),
            requested_by: Some(agent.id),
        };
        match crate::orchestration::run_orchestration(self.state.clone(), req).await {
            Ok(run) => {
                let content = ContentBlock::json(serde_json::json!({
                    "ok": true,
                    "run": run,
                    "next": orchestration_next_hint(&run),
                }))?;
                Ok(CallToolResult::success(vec![content]))
            }
            Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        }
    }

    #[tool(
        name = "pine_orchestrate_status",
        description = "Read an orchestration run (phase timeline, subtasks, attempts, levers, adversarial result, decision summary). Omit run_id for the active run plus recent runs."
    )]
    async fn pine_orchestrate_status(
        &self,
        Parameters(params): Parameters<PineOrchestrateStatusParams>,
    ) -> Result<CallToolResult, McpError> {
        let payload = match params.run_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => match crate::orchestration::get_run(&self.state, id) {
                Some(run) => serde_json::json!({
                    "ok": true,
                    "next": orchestration_next_hint(&run),
                    "run": run,
                }),
                None => {
                    return Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                        "unknown orchestration run: {id}"
                    ))]));
                }
            },
            None => {
                let runs = crate::orchestration::list_runs(&self.state);
                let summaries: Vec<serde_json::Value> = runs
                    .iter()
                    .take(10)
                    .map(|r| {
                        serde_json::json!({
                            "run_id": r.run_id,
                            "goal": r.goal,
                            "phase": r.phase,
                            "playbook": r.playbook,
                            "updated_at": r.updated_at,
                        })
                    })
                    .collect();
                serde_json::json!({
                    "ok": true,
                    "active": crate::orchestration::active_run(&self.state),
                    "runs": summaries,
                })
            }
        };
        Ok(CallToolResult::success(vec![ContentBlock::json(payload)?]))
    }

    #[tool(
        name = "pine_orchestrate_resume",
        description = "Act on a stopped orchestration run: approve (awaiting_approval -> ready_to_land; never lands), retry (re-run failed subtasks), escalate (next tier with failure log), or cancel (releases leases). Landing remains pine_worktree_land with confirmed: true after explicit user approval."
    )]
    async fn pine_orchestrate_resume(
        &self,
        Parameters(params): Parameters<PineOrchestrateResumeParams>,
    ) -> Result<CallToolResult, McpError> {
        let req = crate::models::OrchestrationActionRequest {
            action: params.action,
            note: params.note,
            wait_for_result: params.wait_for_result,
        };
        match crate::orchestration::resume_orchestration(self.state.clone(), &params.run_id, req).await {
            Ok(run) => {
                let content = ContentBlock::json(serde_json::json!({
                    "ok": true,
                    "next": orchestration_next_hint(&run),
                    "run": run,
                }))?;
                Ok(CallToolResult::success(vec![content]))
            }
            Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err)])),
        }
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for PineburstMcpServer {
    fn get_info(&self) -> ServerConfig {
        let mut caps = ServerCapabilities::builder()
            .enable_tools()
            .enable_resources()
            .enable_prompts()
            .build();
        let mut extensions = ExtensionCapabilities::new();
        if let Ok(ui_settings) = serde_json::from_value(serde_json::json!({
            "mimeTypes": [MCP_APP_MIME_TYPE]
        })) {
            extensions.insert("io.modelcontextprotocol/ui".to_string(), ui_settings);
            caps.extensions = Some(extensions);
        }

        ServerConfig::new(caps)
            .with_server_info(Implementation::new("pineburst", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "Pineburst v2.1 Local Trust & Execution OS MCP server. \
                ENTRY POINT: For any non-trivial or multi-file coding task (feature, bugfix, refactor, review), call `pine_orchestrate_run` FIRST with the goal (optional task_type, mode=single|parallel_subtasks|race, subtasks, focus_paths, verify_cmd, acceptance_criteria). The Core engine runs Orient -> Plan (playbook) -> Execute (Standby workers in isolated worktrees) -> Verify (levers + verify_cmd) -> Escalate (fast -> standard -> heavy with the failure log and diff) -> Adversarial (cross-family Breaker) -> Decision, and stops at `ready_to_land` or `awaiting_approval`. \
                SAFETY: The engine never lands, discards, or runs destructive levers. Show the decision summary to the user and land only after explicit approval with `pine_worktree_land` (confirmed: true). Use `pine_orchestrate_status` to read progress and `pine_orchestrate_resume` (approve | retry | escalate | cancel) to act. If the run returns `agent_handoff` (no workers), carry out that plan yourself. \
                DIRECT TOOLS: For small single-step work you may still use `pine_dispatch_worker` (worker_id='auto' honors the active playbook tier/worktree/diff limits), `pine_race_dispatch`, `pine_adversarial_verify`, `pine_decision_card`, `pine_run_lever`, `pine_open`/`pine_graph`, `pine_review_pull`/`pine_review_resolve`, `pine_taste_compile`, and `pine_board_post` for 3-line summaries. \
                BOARD COLLABORATION: Share a 1-line plan on non-trivial start, questions when decisions are needed, and outcome + verification status on completion via `pine_board_post`. If any tool response includes `unread_board_mentions`, read/acknowledge them with `pine_board_read` before continuing and reply via `pine_board_post` when appropriate.",
            )
    }

    async fn initialize(
        &self,
        request: InitializeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<InitializeResult, McpError> {
        context.peer.set_peer_info(request.clone());
        self.ensure_agent_session(&context, Some(&request.client_info));
        self.maybe_register_project_from_context(&context, None)
            .await;
        if request.client_info.name == "pine-cli" {
            let (_, cwd) = Self::extract_headers(&context);
            let allow_tmp = std::env::var("PINEBURST_ALLOW_TMP_PROJECTS")
                .is_ok_and(|value| value.trim() == "1");
            let requested_root = cwd.as_deref().and_then(|path| {
                crate::worktree::normalize_project_root_with_opts(Path::new(path), allow_tmp)
            });
            let active_root = self.state.workspace_root();
            if let Some(root) = requested_root
                .filter(|root| *root != active_root.canonicalize().unwrap_or(active_root.clone()))
            {
                return Err(McpError::invalid_request(
                    format!(
                        "Pineburst is active in {}. Select the project {} before using the CLI.",
                        active_root.display(),
                        root.display()
                    ),
                    None,
                ));
            }
        }
        self.negotiate_initialize(&request)
    }

    async fn on_initialized(&self, context: NotificationContext<RoleServer>) {
        let (_agent, header_cwd) = Self::extract_headers_from_extensions(&context.extensions);
        self.spawn_roots_sync(context.peer, header_cwd);
    }

    async fn on_roots_list_changed(&self, context: NotificationContext<RoleServer>) {
        let (_agent, header_cwd) = Self::extract_headers_from_extensions(&context.extensions);
        self.spawn_roots_sync(context.peer, header_cwd);
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        let supports_cache_hints = context
            .protocol_version()
            .is_some_and(|version| version >= ProtocolVersion::V_2026_07_28);
        let cfg = self
            .state
            .config
            .read()
            .expect("config lock poisoned")
            .clone();
        let tools = self
            .tool_router
            .list_all()
            .into_iter()
            .filter(|tool| is_tool_enabled(tool.name.as_ref(), &cfg))
            .collect();
        Ok(ListToolsResult {
            result_type: Some(ResultType::COMPLETE),
            tools,
            meta: None,
            next_cursor: None,
            ttl_ms: supports_cache_hints.then_some(0),
            cache_scope: supports_cache_hints.then_some(CacheScope::Public),
        })
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        let cfg = self
            .state
            .config
            .read()
            .expect("config lock poisoned")
            .clone();
        if !is_tool_enabled(name, &cfg) {
            return None;
        }
        self.tool_router.get(name).cloned()
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let cfg = self
            .state
            .config
            .read()
            .expect("config lock poisoned")
            .clone();
        if let Some(module) = opt_in_tool_disabled_module(request.name.as_ref(), &cfg) {
            return Ok(disabled_tool_response(module)?.into());
        }
        let tool_name = request.name.to_string();
        let agent_id = self.resolve_agent_id(&context, None);
        let tcc = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        let mut response = self.tool_router.call(tcc).await?;
        self.maybe_inject_unread_board_mentions(&tool_name, &agent_id, &mut response);
        Ok(response)
    }

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, McpError> {
        let prompt = Prompt::new(
            "pine_orchestrate",
            Some("Generate the Pineburst 5-step multi-agent orchestration protocol, Standby Worker roster, Verification Levers, and active Playbook guidance."),
            Some(vec![
                PromptArgument::new("task_type")
                    .with_description("Optional task type or playbook key (e.g. feature, bugfix, review, refactor)")
                    .with_required(false),
                PromptArgument::new("goal")
                    .with_description("Optional session goal or user objective")
                    .with_required(false),
            ]),
        );
        Ok(ListPromptsResult::with_all_items(vec![prompt]))
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, McpError> {
        if request.name != "pine_orchestrate" {
            return Err(McpError::invalid_params(
                format!("unknown prompt: {}", request.name),
                None,
            ));
        }
        let task_type = request
            .arguments
            .as_ref()
            .and_then(|args| args.get("task_type"))
            .and_then(|v| v.as_str());
        let goal = request
            .arguments
            .as_ref()
            .and_then(|args| args.get("goal"))
            .and_then(|v| v.as_str());
        let rendered = crate::orchestration::render_orchestrate_prompt(&self.state, task_type, goal);
        Ok(
            GetPromptResult::new(vec![PromptMessage::new_text(Role::User, rendered)])
                .with_description("Pineburst orchestration protocol and active playbook")
                .into(),
        )
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        let mut resources = vec![
            Resource::new("pine://catalog", "Pineburst Project Catalog")
                .with_description(
                    "Live JSON catalog of workspace files, headers, links, symbols, and architecture guard tags",
                )
                .with_mime_type("application/json"),
            Resource::new("pine://orchestration", "Pineburst Orchestration Protocol")
                .with_description(
                    "Dynamically synthesized 5-step Pineburst multi-agent orchestration protocol, worker pool, levers, and playbooks",
                )
                .with_mime_type("text/markdown"),
            Resource::new(
                "pine://orchestration/playbooks",
                "Pineburst Orchestration Playbooks",
            )
            .with_description("Configured orchestration playbooks and active playbook")
            .with_mime_type("text/markdown"),
        ];
        resources.extend(self.collect_ui_resources());
        Ok(ListResourcesResult::with_all_items(resources))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        match request.uri.as_str() {
            "pine://catalog" => {
                let st = self.state.clone();
                let snap = tokio::task::spawn_blocking(move || crate::librarian::build_catalog(&st))
                    .await
                    .map_err(|e| {
                        McpError::internal_error(format!("catalog build failed: {e}"), None)
                    })?;
                let json_text = serde_json::to_string_pretty(&snap).map_err(|e| {
                    McpError::internal_error(format!("catalog serialize failed: {e}"), None)
                })?;
                let contents = ResourceContents::text(json_text, request.uri)
                    .with_mime_type("application/json");
                Ok(ReadResourceResult::new(vec![contents]).into())
            }
            "pine://orchestration" => {
                let (content, _source, _playbook) =
                    crate::orchestration::render_orchestration_skill(&self.state);
                let contents = ResourceContents::text(content, request.uri)
                    .with_mime_type("text/markdown");
                Ok(ReadResourceResult::new(vec![contents]).into())
            }
            "pine://orchestration/playbooks" => {
                let content = crate::orchestration::render_playbooks(&self.state);
                let contents = ResourceContents::text(content, request.uri)
                    .with_mime_type("text/markdown");
                Ok(ReadResourceResult::new(vec![contents]).into())
            }
            _ => match self.find_ui_resource_html(&request.uri) {
                Some(html) => {
                    let contents = ResourceContents::text(html, request.uri)
                        .with_mime_type(MCP_APP_MIME_TYPE);
                    Ok(ReadResourceResult::new(vec![contents]).into())
                }
                None => Err(McpError::resource_not_found(
                    format!("Resource not found: {}", request.uri),
                    None,
                )),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::PineburstConfig;
    use uuid::Uuid;

    #[test]
    fn ui_resources_collect_and_lookup_from_widgets_and_presets() {
        let dir = std::env::temp_dir().join(format!("pineburst-mcp-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = Arc::new(HubState::new(dir.clone(), 47831, PineburstConfig::default()));
        let server = PineburstMcpServer::new(state.clone(), Some("claude-code".to_string()));

        state.upsert_burst(BurstWidget {
            widget_id: "claude-code::runner".to_string(),
            scope: BurstScope::Agent,
            agent_id: Some("claude-code".to_string()),
            agent_name: Some("claude-code".to_string()),
            title: "Claude Runner".to_string(),
            components: vec![],
            ui_uri: Some("ui://pineburst/claude".to_string()),
            ui_html: Some("<h1>Claude</h1>".to_string()),
            kind: BurstWidgetKind::Action,
            updated_at: chrono::Utc::now(),
        });

        let resources = server.collect_ui_resources();
        assert_eq!(resources.len(), 1);
        assert_eq!(resources[0].uri, "ui://pineburst/claude");
        assert_eq!(
            server.find_ui_resource_html("ui://pineburst/claude").as_deref(),
            Some("<h1>Claude</h1>")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decode_file_uri_and_server_capabilities_include_prompts() {
        assert_eq!(
            decode_file_uri("file:///Users/dev/My%20Repo").as_deref(),
            Some("/Users/dev/My Repo")
        );
        assert_eq!(decode_file_uri("https://example.com"), None);

        let dir = std::env::temp_dir().join(format!("pineburst-mcp-caps-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = Arc::new(HubState::new(dir.clone(), 47831, PineburstConfig::default()));
        let server = PineburstMcpServer::new(state, Some("claude-code".to_string()));
        let info = server.get_info();
        assert!(info.capabilities.tools.is_some());
        assert!(info.capabilities.resources.is_some());
        assert!(info.capabilities.prompts.is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dynamic_tool_filtering_and_disabled_tool_response() {
        let dir = std::env::temp_dir().join(format!("pineburst-mcp-filter-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = Arc::new(HubState::new(dir.clone(), 47831, PineburstConfig::default()));
        let server = PineburstMcpServer::new(state.clone(), Some("claude-code".to_string()));
        let all_tools: Vec<String> = server
            .tool_router
            .list_all()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        assert_eq!(all_tools.len(), 38);

        // Default config: 25 Core tools enabled (18 v1 + 4 v2 Seatbelt + 3 v2.1 orchestration tools)
        let default_cfg = PineburstConfig::default();
        let default_enabled: Vec<&str> = all_tools
            .iter()
            .map(String::as_str)
            .filter(|name| is_tool_enabled(name, &default_cfg))
            .collect();
        assert_eq!(default_enabled.len(), 25);
        for core in [
            "pine_open",
            "pine_burst",
            "pine_clear_burst",
            "pine_run_lever",
            "pine_board_post",
            "pine_board_read",
            "pine_list_workers",
            "pine_register_worker",
            "pine_remove_worker",
            "pine_toggle_worker",
            "pine_dispatch_worker",
            "pine_worker_status",
            "pine_review_pull",
            "pine_review_resolve",
            "pine_worktree_preflight",
            "pine_worktree_land",
            "pine_worktree_discard",
            "pine_ensure_branch",
            "pine_race_dispatch",
            "pine_adversarial_verify",
            "pine_decision_card",
            "pine_taste_compile",
            "pine_orchestrate_run",
            "pine_orchestrate_status",
            "pine_orchestrate_resume",
        ] {
            assert!(default_enabled.contains(&core), "missing core tool {core}");
        }
        for opt_in in [
            "pine_graph",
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
            "pine_semantic_graph",
            "pine_semantic_graph_save_labels",
        ] {
            assert!(
                !default_enabled.contains(&opt_in),
                "opt-in tool {opt_in} should be hidden by default"
            );
        }

        // hooks.enabled exposes pine_graph
        let mut hooks_cfg = PineburstConfig::default();
        hooks_cfg.hooks.enabled = true;
        assert!(is_tool_enabled("pine_graph", &hooks_cfg));
        assert!(!is_tool_enabled("pine_catalog", &hooks_cfg));

        // librarian.enabled exposes pine_graph + 6 librarian/research tools
        let mut lib_cfg = PineburstConfig::default();
        lib_cfg.librarian.enabled = true;
        let lib_count = all_tools
            .iter()
            .filter(|name| is_tool_enabled(name, &lib_cfg))
            .count();
        assert_eq!(lib_count, 32);

        // gatekeeper.enabled exposes 3 lease tools
        let mut gk_cfg = PineburstConfig::default();
        gk_cfg.gatekeeper.enabled = true;
        assert!(is_tool_enabled("pine_claim", &gk_cfg));
        assert!(is_tool_enabled("pine_release", &gk_cfg));
        assert!(is_tool_enabled("pine_resources", &gk_cfg));

        // proactive.enabled exposes pine_proactive_status
        let mut pro_cfg = PineburstConfig::default();
        pro_cfg.proactive.enabled = true;
        assert!(is_tool_enabled("pine_proactive_status", &pro_cfg));

        // semantic_graph.enabled exposes the 2 Semantic Tree Graph tools
        let mut sem_cfg = PineburstConfig::default();
        sem_cfg.semantic_graph.enabled = true;
        assert!(is_tool_enabled("pine_semantic_graph", &sem_cfg));
        assert!(is_tool_enabled("pine_semantic_graph_save_labels", &sem_cfg));
        assert_eq!(
            opt_in_tool_disabled_module("pine_semantic_graph", &default_cfg),
            Some("semantic_graph")
        );

        // Disabled tool structured response payload
        assert_eq!(
            opt_in_tool_disabled_module("pine_graph", &default_cfg),
            Some("hooks")
        );
        assert_eq!(
            opt_in_tool_disabled_module("pine_catalog", &default_cfg),
            Some("librarian")
        );
        assert_eq!(
            opt_in_tool_disabled_module("pine_claim", &default_cfg),
            Some("gatekeeper")
        );
        assert_eq!(
            opt_in_tool_disabled_module("pine_proactive_status", &default_cfg),
            Some("proactive")
        );
        let res = disabled_tool_response("librarian").unwrap();
        assert_ne!(res.is_error, Some(true));
        let txt = res.content[0].as_text().unwrap().text.as_str();
        let parsed: serde_json::Value = serde_json::from_str(txt).unwrap();
        assert_eq!(parsed["status"], "disabled");
        assert_eq!(parsed["module"], "librarian");
        assert_eq!(
            parsed["hint"],
            "Enable librarian.enabled in .pineburst.json or Settings > Advanced Modules."
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn mcp_tools_record_agent_activity_and_trajectory() {
        let dir = std::env::temp_dir().join(format!("pineburst-mcp-act-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/demo.rs"), "pub fn greet() {}\n").unwrap();

        let mut cfg = PineburstConfig::default();
        cfg.librarian.enabled = true;
        cfg.hooks.enabled = true;
        cfg.worker_pool.workers.push(WorkerConfig {
            id: "fast-echo".to_string(),
            display_name: "Fast Echo".to_string(),
            role: "Coding".to_string(),
            fruit_icon: None,
            enabled: true,
            auto_worktree: false,
            fallback_worker_id: None,
            tier: WorkerTier::Fast,
            model_family: Some("local".to_string()),
            verify_cmd: None,
            max_verify_retries: 0,
            max_diff_lines: None,
            runner: WorkerRunnerConfig::Cli {
                command: "echo".to_string(),
                args: vec!["done".to_string()],
                cwd: None,
            },
        });

        let state = Arc::new(HubState::new_with_registry_opts(
            dir.clone(),
            0,
            cfg,
            false,
        ));
        let app = crate::hub::build_router(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let mcp_url = format!("http://127.0.0.1:{port}/mcp");

        let init_resp = client
            .post(&mcp_url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("x-pineburst-agent", "antigravity")
            .header("x-pineburst-cwd", dir.to_string_lossy().as_ref())
            .json(&serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": {},
                    "clientInfo": {"name": "antigravity", "version": "1.0"}
                }
            }))
            .send()
            .await
            .unwrap();
        assert!(init_resp.status().is_success());
        let session_id = init_resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .to_string();

        let _ = client
            .post(&mcp_url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("x-pineburst-agent", "antigravity")
            .header("mcp-session-id", &session_id)
            .json(&serde_json::json!({
                "jsonrpc": "2.0",
                "method": "notifications/initialized"
            }))
            .send()
            .await
            .unwrap();

        // Call pine_brief -> records Reading + Read trajectory
        let brief_resp = client
            .post(&mcp_url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("x-pineburst-agent", "antigravity")
            .header("mcp-session-id", &session_id)
            .json(&serde_json::json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "pine_brief",
                    "arguments": {
                        "task": "Inspect greet",
                        "focus_paths": ["src/demo.rs"]
                    }
                }
            }))
            .send()
            .await
            .unwrap();
        assert!(brief_resp.status().is_success());
        let _brief_body = brief_resp.text().await.unwrap();

        // Call pine_dispatch_worker with worker_id="auto" -> records Editing + Open trajectory
        let disp_resp = client
            .post(&mcp_url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("x-pineburst-agent", "antigravity")
            .header("mcp-session-id", &session_id)
            .json(&serde_json::json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "pine_dispatch_worker",
                    "arguments": {
                        "worker_id": "auto",
                        "task": "Fix lint in demo",
                        "related_path": "src/demo.rs",
                        "wait_for_result": true
                    }
                }
            }))
            .send()
            .await
            .unwrap();
        assert!(disp_resp.status().is_success());
        let _disp_body = disp_resp.text().await.unwrap();

        let agent = state.agents.get("antigravity").expect("agent tracked");
        assert_eq!(agent.active_file.as_deref(), Some("src/demo.rs"));
        drop(agent);

        let traj = state.get_trajectory(Some("antigravity"));
        assert!(traj.iter().any(|t| t.kind == TrajectoryKind::Read && t.path == "src/demo.rs"));
        assert!(traj.iter().any(|t| t.kind == TrajectoryKind::Open && t.path == "src/demo.rs"));

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn parse_mcp_sse_json(body: &str) -> serde_json::Value {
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
                return serde_json::from_str(&data_lines.join("\n"))
                    .expect("valid JSON in SSE data");
            }
        }
        serde_json::from_str(body).expect("valid JSON response")
    }

    async fn mcp_call_tool(
        client: &reqwest::Client,
        mcp_url: &str,
        agent: &str,
        session_id: &str,
        id: u64,
        name: &str,
        arguments: serde_json::Value,
    ) -> serde_json::Value {
        let resp = client
            .post(mcp_url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("x-pineburst-agent", agent)
            .header("mcp-session-id", session_id)
            .json(&serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": {
                    "name": name,
                    "arguments": arguments
                }
            }))
            .send()
            .await
            .unwrap();
        assert!(resp.status().is_success());
        let body = resp.text().await.unwrap();
        parse_mcp_sse_json(&body)
    }

    async fn init_mcp_http_session(
        client: &reqwest::Client,
        mcp_url: &str,
        agent: &str,
        cwd: &Path,
    ) -> String {
        let init_resp = client
            .post(mcp_url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("x-pineburst-agent", agent)
            .header("x-pineburst-cwd", cwd.to_string_lossy().as_ref())
            .json(&serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": {},
                    "clientInfo": {"name": agent, "version": "1.0"}
                }
            }))
            .send()
            .await
            .unwrap();
        assert!(init_resp.status().is_success());
        let session_id = init_resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .to_string();

        let notif = client
            .post(mcp_url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("x-pineburst-agent", agent)
            .header("mcp-session-id", &session_id)
            .json(&serde_json::json!({
                "jsonrpc": "2.0",
                "method": "notifications/initialized"
            }))
            .send()
            .await
            .unwrap();
        assert!(notif.status().is_success());
        session_id
    }

    #[tokio::test]
    async fn mcp_tool_response_injects_unread_board_mentions_until_read() {
        let dir = std::env::temp_dir().join(format!("pineburst-mcp-mention-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/auth.rs"), "pub fn verify() {}\n").unwrap();

        let state = Arc::new(HubState::new_with_registry_opts(
            dir.clone(),
            0,
            PineburstConfig::default(),
            false,
        ));
        let app = crate::hub::build_router(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let mcp_url = format!("http://127.0.0.1:{port}/mcp");
        let sid = init_mcp_http_session(&client, &mcp_url, "claude-code", &dir).await;

        let mention_msg = state.post_board_message(
            "user",
            None,
            "@claude-code please verify auth middleware".to_string(),
            Some("src/auth.rs".to_string()),
        );

        // Calling pine_open should inject unread_board_mentions + board_hint
        let open_res = mcp_call_tool(
            &client,
            &mcp_url,
            "claude-code",
            &sid,
            2,
            "pine_open",
            serde_json::json!({
                "path": "src/auth.rs",
                "start_line": 1
            }),
        )
        .await;
        let payload: serde_json::Value = serde_json::from_str(
            open_res["result"]["content"][0]["text"].as_str().unwrap(),
        )
        .unwrap();
        assert_eq!(payload["ok"], true);
        let unread = payload["unread_board_mentions"].as_array().unwrap();
        assert_eq!(unread.len(), 1);
        assert_eq!(unread[0]["id"], mention_msg.id);
        assert_eq!(unread[0]["from"], "user");
        assert!(payload["board_hint"].as_str().is_some());

        // Calling pine_board_read acknowledges the mention and updates cursor
        let read_res = mcp_call_tool(
            &client,
            &mcp_url,
            "claude-code",
            &sid,
            3,
            "pine_board_read",
            serde_json::json!({ "mention_only": true }),
        )
        .await;
        let read_payload: serde_json::Value = serde_json::from_str(
            read_res["result"]["content"][0]["text"].as_str().unwrap(),
        )
        .unwrap();
        assert_eq!(read_payload["count"], 1);
        assert!(read_payload.get("unread_board_mentions").is_none());

        // Subsequent tool call no longer receives unread_board_mentions
        let open_res_after = mcp_call_tool(
            &client,
            &mcp_url,
            "claude-code",
            &sid,
            4,
            "pine_open",
            serde_json::json!({
                "path": "src/auth.rs",
                "start_line": 1
            }),
        )
        .await;
        let payload_after: serde_json::Value = serde_json::from_str(
            open_res_after["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert!(payload_after.get("unread_board_mentions").is_none());

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn mcp_auto_board_posts_for_note_review_and_branch() {
        let dir = std::env::temp_dir().join(format!("pineburst-mcp-auto-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/lib.rs"), "pub fn check() {}\n").unwrap();

        let git = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .args(args)
                .current_dir(&dir)
                .status()
                .unwrap();
            assert!(status.success(), "git {:?} failed", args);
        };
        git(&["init", "-b", "main"]);
        git(&["config", "user.email", "test@pineburst.dev"]);
        git(&["config", "user.name", "Test"]);
        git(&["add", "."]);
        git(&["commit", "-m", "init"]);

        let state = Arc::new(HubState::new_with_registry_opts(
            dir.clone(),
            0,
            PineburstConfig::default(),
            false,
        ));
        let review = crate::reviews::create(
            &state,
            crate::models::CreateReviewRequest {
                path: "src/lib.rs".to_string(),
                start_line: 1,
                end_line: 1,
                snippet: Some("pub fn check() {}".to_string()),
                comment: "Add doc comment".to_string(),
                branch_name: None,
                worktree_path: None,
                job_id: None,
            },
        )
        .unwrap();

        let app = crate::hub::build_router(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let mcp_url = format!("http://127.0.0.1:{port}/mcp");
        let sid = init_mcp_http_session(&client, &mcp_url, "codex", &dir).await;

        // 1) pine_open without note does NOT post
        let _ = mcp_call_tool(
            &client,
            &mcp_url,
            "codex",
            &sid,
            2,
            "pine_open",
            serde_json::json!({ "path": "src/lib.rs", "start_line": 1 }),
        )
        .await;
        assert!(state.read_board_messages(None, None, false).is_empty());

        // 2) pine_open with note posts code_note once, deduplicated within 30s
        let _ = mcp_call_tool(
            &client,
            &mcp_url,
            "codex",
            &sid,
            3,
            "pine_open",
            serde_json::json!({
                "path": "src/lib.rs",
                "start_line": 1,
                "title": "Auth Check",
                "note": "Needs rate limiting"
            }),
        )
        .await;
        let _ = mcp_call_tool(
            &client,
            &mcp_url,
            "codex",
            &sid,
            4,
            "pine_open",
            serde_json::json!({
                "path": "src/lib.rs",
                "start_line": 1,
                "title": "Auth Check",
                "note": "Needs rate limiting"
            }),
        )
        .await;
        let board_after_note = state.read_board_messages(None, None, false);
        let note_cards: Vec<_> = board_after_note
            .iter()
            .filter(|m| m.metadata.as_ref().and_then(|v| v.get("kind")) == Some(&serde_json::json!("code_note")))
            .collect();
        assert_eq!(note_cards.len(), 1);
        assert!(note_cards[0].content.contains("Auth Check: Needs rate limiting"));

        // 3) pine_review_resolve posts review_resolved
        let _ = mcp_call_tool(
            &client,
            &mcp_url,
            "codex",
            &sid,
            5,
            "pine_review_resolve",
            serde_json::json!({
                "ids": [review.id],
                "note": "Added doc comment"
            }),
        )
        .await;
        let board_after_review = state.read_board_messages(None, None, false);
        assert!(board_after_review.iter().any(|m| {
            m.metadata.as_ref().and_then(|v| v.get("kind"))
                == Some(&serde_json::json!("review_resolved"))
                && m.content.contains("Resolved 1 review comment(s)")
        }));

        // 4) pine_ensure_branch posts branch_switched when created/switched
        let _ = mcp_call_tool(
            &client,
            &mcp_url,
            "codex",
            &sid,
            6,
            "pine_ensure_branch",
            serde_json::json!({ "branch_name": "pine/test-auto" }),
        )
        .await;
        let board_after_branch = state.read_board_messages(None, None, false);
        assert!(board_after_branch.iter().any(|m| {
            m.metadata.as_ref().and_then(|v| v.get("kind"))
                == Some(&serde_json::json!("branch_switched"))
                && m.content.contains("Switched to branch pine/test-auto")
        }));

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

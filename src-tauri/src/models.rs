use std::collections::HashMap;

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Reading,
    Editing,
    Idle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSession {
    pub id: String,
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub avatar: String,
    pub cwd: Option<String>,
    pub client_name: Option<String>,
    pub status: AgentStatus,
    pub last_seen: DateTime<Utc>,
    pub active_file: Option<String>,
    pub active_line: Option<u32>,
    #[serde(default)]
    pub branch_name: Option<String>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub is_worktree: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeLocation {
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub title: Option<String>,
    pub note: Option<String>,
    pub agent_id: String,
    pub agent_name: String,
    pub agent_color: String,
    #[serde(default)]
    pub agent_avatar: Option<String>,
    pub opened_at: DateTime<Utc>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub branch_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PulseAction {
    Read,
    Edit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PulseCursor {
    pub agent_id: String,
    pub agent_name: String,
    pub agent_color: String,
    #[serde(default)]
    pub agent_avatar: Option<String>,
    pub action: PulseAction,
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub branch_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineDiffKind {
    Added,
    Modified,
    Deleted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LineDiff {
    pub line: u32,
    pub kind: LineDiffKind,
    pub old_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InlineNote {
    pub id: String,
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub title: Option<String>,
    pub note: String,
    pub agent_id: String,
    pub agent_name: String,
    pub agent_color: String,
    #[serde(default)]
    pub agent_avatar: Option<String>,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub branch_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilePayload {
    pub path: String,
    pub content: String,
    pub language: String,
    pub diffs: Vec<LineDiff>,
    pub notes: Vec<InlineNote>,
    pub pulses: Vec<PulseCursor>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub branch_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchNode {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub is_root: bool,
    #[serde(default)]
    pub node_type: Option<String>,
    #[serde(default)]
    pub arch_status: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchEdge {
    pub id: String,
    pub source: String,
    pub target: String,
    pub relation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchGraph {
    pub root_symbol: String,
    pub path: String,
    pub depth: u32,
    pub source: String,
    pub nodes: Vec<BranchNode>,
    pub edges: Vec<BranchEdge>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BurstScope {
    Agent,
    Global,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BurstComponent {
    Button {
        id: String,
        label: String,
        command: String,
        #[serde(default)]
        destructive: bool,
        #[serde(default)]
        variant: Option<String>,
        #[serde(default)]
        cwd: Option<String>,
    },
    Checkbox {
        id: String,
        label: String,
        #[serde(default)]
        default_value: bool,
        #[serde(default)]
        description: Option<String>,
    },
    Input {
        id: String,
        label: String,
        #[serde(default)]
        placeholder: Option<String>,
        #[serde(default)]
        default_value: Option<String>,
    },
    Select {
        id: String,
        label: String,
        options: Vec<String>,
        #[serde(default)]
        default_value: Option<String>,
    },
    Text {
        id: String,
        content: String,
        #[serde(default)]
        variant: Option<String>,
    },
    Badge {
        id: String,
        label: String,
        #[serde(default)]
        variant: Option<String>,
    },
    Divider {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        label: Option<String>,
    },
    UiResource {
        id: String,
        uri: String,
        #[serde(default)]
        html: Option<String>,
        #[serde(default)]
        height: Option<u32>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum BurstWidgetKind {
    Lever,
    #[default]
    Action,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BurstWidget {
    pub widget_id: String,
    pub scope: BurstScope,
    pub agent_id: Option<String>,
    pub agent_name: Option<String>,
    pub title: String,
    pub components: Vec<BurstComponent>,
    pub ui_uri: Option<String>,
    pub ui_html: Option<String>,
    #[serde(default)]
    pub kind: BurstWidgetKind,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamStatus {
    Running,
    Success,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamSource {
    Stdout,
    Stderr,
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamChunk {
    pub run_id: String,
    pub stream: StreamSource,
    pub line: String,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamRun {
    pub run_id: String,
    pub widget_id: Option<String>,
    pub label: String,
    pub command: String,
    pub cwd: Option<String>,
    pub status: StreamStatus,
    pub exit_code: Option<i32>,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub chunks: Vec<StreamChunk>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BurstPreset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub scope: BurstScope,
    pub title: String,
    #[serde(default)]
    pub components: Vec<BurstComponent>,
    #[serde(default)]
    pub ui_uri: Option<String>,
    #[serde(default)]
    pub ui_html: Option<String>,
    #[serde(default)]
    pub kind: BurstWidgetKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspServerConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HooksConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub auto_follow: bool,
    #[serde(default)]
    pub destructive_patterns: Vec<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkerRunnerConfig {
    Cli {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        cwd: Option<String>,
    },
    OpenaiCompatible {
        base_url: String,
        model: String,
        #[serde(default)]
        api_key_env: Option<String>,
        #[serde(default)]
        system_prompt: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum WorkerTier {
    Heavy,
    #[default]
    Standard,
    Fast,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkerConfig {
    pub id: String,
    pub display_name: String,
    pub role: String,
    #[serde(default)]
    pub fruit_icon: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub auto_worktree: bool,
    #[serde(default)]
    pub fallback_worker_id: Option<String>,
    #[serde(default)]
    pub tier: WorkerTier,
    #[serde(default)]
    pub model_family: Option<String>,
    #[serde(default)]
    pub verify_cmd: Option<String>,
    #[serde(default)]
    pub max_verify_retries: u32,
    #[serde(default)]
    pub max_diff_lines: Option<u32>,
    pub runner: WorkerRunnerConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerPoolConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub default_verify_cmd: Option<String>,
    #[serde(default)]
    pub workers: Vec<WorkerConfig>,
}

impl Default for WorkerPoolConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            default_verify_cmd: None,
            workers: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerStatus {
    Standby,
    Running,
    Verifying,
    Disabled,
    Exhausted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerView {
    pub id: String,
    pub display_name: String,
    pub role: String,
    #[serde(default)]
    pub fruit_icon: Option<String>,
    pub enabled: bool,
    pub auto_worktree: bool,
    #[serde(default)]
    pub fallback_worker_id: Option<String>,
    #[serde(default)]
    pub tier: WorkerTier,
    #[serde(default)]
    pub model_family: Option<String>,
    #[serde(default)]
    pub verify_cmd: Option<String>,
    #[serde(default)]
    pub max_verify_retries: u32,
    #[serde(default)]
    pub max_diff_lines: Option<u32>,
    pub runner: WorkerRunnerConfig,
    pub status: WorkerStatus,
    pub color: String,
    pub avatar: String,
    #[serde(default)]
    pub active_job_id: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub last_run_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_stream_id: Option<String>,
    #[serde(default)]
    pub total_runs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DiffStat {
    pub files_changed: u32,
    pub insertions: u32,
    pub deletions: u32,
    pub total_lines: u32,
    pub blast_radius_warning: bool,
    #[serde(default)]
    pub max_diff_lines: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerJobStatus {
    Running,
    Verifying,
    Verified,
    Done,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeLandMode {
    SquashMerge,
    ApplyPatch,
    PushPr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeLandStatus {
    Ready,
    Landed,
    Discarded,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WorktreePreflightRequest {
    pub worktree_path: String,
    pub worker_id: Option<String>,
    pub job_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorktreePreflightResponse {
    pub worktree_path: String,
    pub source_branch: String,
    pub target_branch: String,
    pub target_dirty: bool,
    pub target_dirty_files: Vec<String>,
    pub has_changes: bool,
    pub ahead_commits: u32,
    pub uncommitted_files: Vec<String>,
    pub changed_files: Vec<String>,
    pub protected_files_touched: Vec<String>,
    pub diff_stat: DiffStat,
    pub conflicts: Vec<String>,
    pub can_land_squash: bool,
    pub can_land_patch: bool,
    pub default_commit_message: String,
    pub warning: Option<String>,
    #[serde(default)]
    pub decision_summary: Option<DecisionSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WorktreeLandRequest {
    pub worktree_path: String,
    pub worker_id: Option<String>,
    pub job_id: Option<String>,
    pub mode: WorktreeLandMode,
    pub commit_message: Option<String>,
    pub cleanup: Option<bool>,
    pub run_post_verify: Option<bool>,
    pub allow_dirty_target: Option<bool>,
    #[serde(default)]
    pub automerge: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorktreeLandResponse {
    pub status: WorktreeLandStatus,
    pub mode: WorktreeLandMode,
    pub target_branch: String,
    pub landed_commit: Option<String>,
    #[serde(default)]
    pub pr_url: Option<String>,
    pub cleaned_up: bool,
    pub stream_run_id: String,
    pub post_verify_passed: Option<bool>,
    pub post_verify_stream_id: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WorktreeDiscardRequest {
    pub worktree_path: String,
    pub worker_id: Option<String>,
    pub job_id: Option<String>,
    pub delete_branch: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorktreeAvailability {
    pub available: bool,
    pub status: WorktreeLandStatus,
    pub worker_id: Option<String>,
    pub job_id: Option<String>,
    pub verified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerJob {
    #[serde(default)]
    pub board_message_id: Option<u64>,
    #[serde(default)]
    pub land_status: Option<WorktreeLandStatus>,
    pub job_id: String,
    pub worker_id: String,
    #[serde(default)]
    pub requested_by: Option<String>,
    #[serde(default)]
    pub delegated_from: Option<String>,
    pub task: String,
    #[serde(default)]
    pub related_path: Option<String>,
    pub status: WorkerJobStatus,
    #[serde(default)]
    pub stream_run_id: Option<String>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub branch_name: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub verify_cmd: Option<String>,
    #[serde(default)]
    pub acceptance_criteria: Option<String>,
    #[serde(default)]
    pub verify_attempts: u32,
    #[serde(default)]
    pub verify_output: Option<String>,
    #[serde(default)]
    pub verify_stream_id: Option<String>,
    #[serde(default)]
    pub diff_stat: Option<DiffStat>,
    #[serde(default)]
    pub battle_tested: bool,
    #[serde(default)]
    pub adversarial_result: Option<AdversarialGateResult>,
    #[serde(default)]
    pub decision_summary: Option<DecisionSummary>,
    #[serde(default)]
    pub estimated_cost_usd: Option<f64>,
    #[serde(default)]
    pub routed_tier: Option<WorkerTier>,
    #[serde(default)]
    pub race_id: Option<String>,
    pub started_at: DateTime<Utc>,
    #[serde(default)]
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerPoolSnapshot {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub default_verify_cmd: Option<String>,
    #[serde(default)]
    pub workers: Vec<WorkerView>,
    #[serde(default)]
    pub jobs: Vec<WorkerJob>,
}

impl Default for WorkerPoolSnapshot {
    fn default() -> Self {
        Self {
            enabled: true,
            default_verify_cmd: None,
            workers: Vec::new(),
            jobs: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailableWorkerInfo {
    pub id: String,
    pub display_name: String,
    pub role: String,
    #[serde(default)]
    pub fruit_icon: Option<String>,
    pub status: WorkerStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DispatchWorkerRequest {
    pub worker_id: String,
    pub task: String,
    #[serde(default)]
    pub related_path: Option<String>,
    #[serde(default)]
    pub wait_for_result: Option<bool>,
    #[serde(default)]
    pub requested_by: Option<String>,
    #[serde(default)]
    pub verify_cmd: Option<String>,
    #[serde(default)]
    pub acceptance_criteria: Option<String>,
    /// Force an isolated git worktree for this job (playbook `force_worktree`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force_worktree: Option<bool>,
    /// Tighter blast-radius limit for this job (playbook `max_diff_lines`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_diff_lines: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DispatchWorkerResponse {
    pub status: String,
    pub worker_id: String,
    #[serde(default)]
    pub job_id: Option<String>,
    #[serde(default)]
    pub stream_run_id: Option<String>,
    #[serde(default)]
    pub delegated_to: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(default)]
    pub available_workers: Vec<AvailableWorkerInfo>,
    #[serde(default)]
    pub verified: Option<bool>,
    #[serde(default)]
    pub diff_stat: Option<DiffStat>,
    #[serde(default)]
    pub verify_cmd: Option<String>,
    #[serde(default)]
    pub verify_output: Option<String>,
    #[serde(default)]
    pub verify_attempts: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunLeverRequest {
    pub widget_id: String,
    pub button_id: String,
    #[serde(default)]
    pub inputs: Option<HashMap<String, serde_json::Value>>,
    #[serde(default)]
    pub confirmed: Option<bool>,
    #[serde(default)]
    pub skip_board_post: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunLeverResponse {
    pub widget_id: String,
    pub button_id: String,
    pub label: String,
    pub command: String,
    pub run_id: String,
    pub exit_code: Option<i32>,
    pub passed: bool,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RerunVerifyRequest {
    #[serde(default)]
    pub verify_cmd: Option<String>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub job_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerTestResult {
    pub worker_id: String,
    pub ok: bool,
    pub message: String,
    #[serde(default)]
    pub latency_ms: Option<u64>,
    #[serde(default)]
    pub http_status: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToggleWorkerRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitConfig {
    #[serde(default = "default_auto_branch")]
    pub auto_branch: bool,
    #[serde(default = "default_branch_prefix")]
    pub branch_prefix: String,
    #[serde(default)]
    pub pr_automerge_label: bool,
    #[serde(default = "default_base_branches")]
    pub base_branches: Vec<String>,
}

impl Default for GitConfig {
    fn default() -> Self {
        Self {
            auto_branch: default_auto_branch(),
            branch_prefix: default_branch_prefix(),
            pr_automerge_label: false,
            base_branches: default_base_branches(),
        }
    }
}

fn default_auto_branch() -> bool {
    true
}

fn default_branch_prefix() -> String {
    "pine/".to_string()
}

fn default_base_branches() -> Vec<String> {
    vec!["main".to_string(), "master".to_string()]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardConfig {
    #[serde(default = "default_auto_post_events")]
    pub auto_post_events: bool,
}

impl Default for BoardConfig {
    fn default() -> Self {
        Self {
            auto_post_events: default_auto_post_events(),
        }
    }
}

fn default_auto_post_events() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PineburstConfig {
    #[serde(default)]
    pub presets: Vec<BurstPreset>,
    #[serde(default)]
    pub lsp: HashMap<String, LspServerConfig>,
    #[serde(default)]
    pub hooks: HooksConfig,
    #[serde(default)]
    pub worker_pool: WorkerPoolConfig,
    #[serde(default)]
    pub librarian: LibrarianConfig,
    #[serde(default)]
    pub research: ResearchConfig,
    #[serde(default)]
    pub architecture_guard: ArchitectureGuardConfig,
    #[serde(default)]
    pub gatekeeper: GatekeeperConfig,
    #[serde(default)]
    pub orchestration: OrchestrationConfig,
    #[serde(default)]
    pub proactive: ProactiveConfig,
    #[serde(default)]
    pub git: GitConfig,
    #[serde(default)]
    pub board: BoardConfig,
    #[serde(default)]
    pub adversarial_gate: AdversarialGateConfig,
    #[serde(default)]
    pub taste_compiler: TasteCompilerConfig,
    #[serde(default)]
    pub speculative: SpeculativeConfig,
    #[serde(default)]
    pub pr_receipt: PrReceiptConfig,
    #[serde(default)]
    pub cost_router: CostRouterConfig,
    #[serde(default)]
    pub semantic_graph: SemanticGraphConfig,
}

fn default_librarian_worker_id() -> String {
    "librarian".to_string()
}

fn default_doc_roots() -> Vec<String> {
    vec![
        "docs".to_string(),
        "README.md".to_string(),
        "ARCHITECTURE.md".to_string(),
    ]
}

fn default_ignore_patterns() -> Vec<String> {
    vec![
        ".git".to_string(),
        "node_modules".to_string(),
        "target".to_string(),
        "dist".to_string(),
        ".pineburst-worktrees".to_string(),
    ]
}

fn default_brief_tokens() -> u32 {
    2400
}

fn default_max_moves_per_plan() -> u32 {
    20
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TidyRulesConfig {
    #[serde(default = "default_max_moves_per_plan")]
    pub max_moves_per_plan: u32,
    #[serde(default = "default_true")]
    pub require_worktree: bool,
    #[serde(default = "default_true")]
    pub require_verify_pass: bool,
    #[serde(default = "default_true")]
    pub require_approval: bool,
}

impl Default for TidyRulesConfig {
    fn default() -> Self {
        Self {
            max_moves_per_plan: default_max_moves_per_plan(),
            require_worktree: true,
            require_verify_pass: true,
            require_approval: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibrarianConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_librarian_worker_id")]
    pub worker_id: String,
    #[serde(default = "default_doc_roots")]
    pub doc_roots: Vec<String>,
    #[serde(default = "default_ignore_patterns")]
    pub ignore_patterns: Vec<String>,
    #[serde(default = "default_brief_tokens")]
    pub default_brief_max_tokens: u32,
    #[serde(default = "default_true")]
    pub always_include_excluded_candidates: bool,
    #[serde(default = "default_true")]
    pub auto_inject_worker_brief: bool,
    #[serde(default)]
    pub tidy_rules: TidyRulesConfig,
}

impl Default for LibrarianConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            worker_id: default_librarian_worker_id(),
            doc_roots: default_doc_roots(),
            ignore_patterns: default_ignore_patterns(),
            default_brief_max_tokens: default_brief_tokens(),
            always_include_excluded_candidates: true,
            auto_inject_worker_brief: true,
            tidy_rules: TidyRulesConfig::default(),
        }
    }
}

fn default_research_root() -> String {
    "docs/research".to_string()
}

fn default_expires_days() -> u32 {
    90
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResearchConfig {
    #[serde(default = "default_research_root")]
    pub root: String,
    #[serde(default = "default_expires_days")]
    pub default_expires_after_days: u32,
    #[serde(default = "default_true")]
    pub check_related_deps_staleness: bool,
    #[serde(default = "default_true")]
    pub include_in_brief: bool,
}

impl Default for ResearchConfig {
    fn default() -> Self {
        Self {
            root: default_research_root(),
            default_expires_after_days: default_expires_days(),
            check_related_deps_staleness: true,
            include_in_brief: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanonicalRule {
    pub topic: String,
    pub path: String,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoNotMimicRule {
    pub pattern: String,
    pub reason: String,
    pub prefer_instead: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForbiddenImportRule {
    pub from: String,
    pub to: String,
}

fn default_max_file_lines_growth() -> u32 {
    500
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchitectureGuardConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub ratchet_diff_only: bool,
    #[serde(default)]
    pub canonical: Vec<CanonicalRule>,
    #[serde(default)]
    pub do_not_mimic: Vec<DoNotMimicRule>,
    #[serde(default)]
    pub frozen_paths: Vec<String>,
    #[serde(default)]
    pub forbidden_imports: Vec<ForbiddenImportRule>,
    #[serde(default = "default_max_file_lines_growth")]
    pub max_file_lines_on_growth: u32,
}

impl Default for ArchitectureGuardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            ratchet_diff_only: true,
            canonical: Vec::new(),
            do_not_mimic: Vec::new(),
            frozen_paths: Vec::new(),
            forbidden_imports: Vec::new(),
            max_file_lines_on_growth: default_max_file_lines_growth(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceLimitConfig {
    pub max_concurrency: u32,
}

fn default_lease_ttl() -> u64 {
    300
}

fn default_protected_paths() -> Vec<String> {
    vec![
        ".pineburst.json".to_string(),
        "src-tauri/Cargo.toml".to_string(),
        "package.json".to_string(),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatekeeperConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_lease_ttl")]
    pub default_lease_ttl_sec: u64,
    #[serde(default = "default_true")]
    pub soft_lock_warning: bool,
    #[serde(default = "default_protected_paths")]
    pub protected_paths: Vec<String>,
    #[serde(default)]
    pub resource_limits: HashMap<String, ResourceLimitConfig>,
}

impl Default for GatekeeperConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            default_lease_ttl_sec: default_lease_ttl(),
            soft_lock_warning: true,
            protected_paths: default_protected_paths(),
            resource_limits: HashMap::new(),
        }
    }
}

/// How an orchestration run executes its subtasks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    #[default]
    Single,
    ParallelSubtasks,
    Race,
}

impl ExecutionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ExecutionMode::Single => "single",
            ExecutionMode::ParallelSubtasks => "parallel_subtasks",
            ExecutionMode::Race => "race",
        }
    }
}

impl std::fmt::Display for ExecutionMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What the orchestration engine does when a subtask fails verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum EscalationPolicy {
    /// Retry, then escalate to the next tier (fast -> standard -> heavy).
    #[default]
    RetryThenEscalate,
    /// Race two workers of different model families on the failed subtask.
    RaceFallback,
    /// Stop the run at the first failure.
    FailFast,
}

impl EscalationPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            EscalationPolicy::RetryThenEscalate => "retry_then_escalate",
            EscalationPolicy::RaceFallback => "race_fallback",
            EscalationPolicy::FailFast => "fail_fast",
        }
    }
}

impl std::fmt::Display for EscalationPolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PlaybookConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ExecutionMode>,
    #[serde(default)]
    pub preferred_impl_tier: Option<WorkerTier>,
    #[serde(default)]
    pub preferred_review_worker: Option<String>,
    #[serde(default)]
    pub require_doc_sync: Option<bool>,
    #[serde(default)]
    pub prefer_minimal_diff: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force_worktree: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_adversarial: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_levers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escalation_policy: Option<EscalationPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_diff_lines: Option<u32>,
    /// Read-only playbooks (e.g. `review`) must not edit files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only: Option<bool>,
}

impl PlaybookConfig {
    /// Overlay `self` (user config) on top of `base` (built-in): user values win field by field.
    pub fn overlay_on(&self, base: &PlaybookConfig) -> PlaybookConfig {
        PlaybookConfig {
            mode: self.mode.or(base.mode),
            preferred_impl_tier: self.preferred_impl_tier.or(base.preferred_impl_tier),
            preferred_review_worker: self
                .preferred_review_worker
                .clone()
                .or_else(|| base.preferred_review_worker.clone()),
            require_doc_sync: self.require_doc_sync.or(base.require_doc_sync),
            prefer_minimal_diff: self.prefer_minimal_diff.or(base.prefer_minimal_diff),
            force_worktree: self.force_worktree.or(base.force_worktree),
            run_adversarial: self.run_adversarial.or(base.run_adversarial),
            required_levers: if self.required_levers.is_empty() {
                base.required_levers.clone()
            } else {
                self.required_levers.clone()
            },
            escalation_policy: self.escalation_policy.or(base.escalation_policy),
            max_diff_lines: self.max_diff_lines.or(base.max_diff_lines),
            read_only: self.read_only.or(base.read_only),
        }
    }
}

/// Built-in playbooks shipped with Pineburst. User `orchestration.playbooks` entries
/// with the same key override these field by field.
pub fn builtin_playbooks() -> HashMap<String, PlaybookConfig> {
    let mut map = HashMap::new();
    map.insert(
        "feature".to_string(),
        PlaybookConfig {
            preferred_impl_tier: Some(WorkerTier::Standard),
            force_worktree: Some(true),
            run_adversarial: Some(true),
            require_doc_sync: Some(true),
            ..Default::default()
        },
    );
    map.insert(
        "bugfix".to_string(),
        PlaybookConfig {
            preferred_impl_tier: Some(WorkerTier::Fast),
            force_worktree: Some(true),
            run_adversarial: Some(true),
            prefer_minimal_diff: Some(true),
            escalation_policy: Some(EscalationPolicy::RetryThenEscalate),
            ..Default::default()
        },
    );
    map.insert(
        "refactor".to_string(),
        PlaybookConfig {
            preferred_impl_tier: Some(WorkerTier::Heavy),
            force_worktree: Some(true),
            run_adversarial: Some(true),
            required_levers: vec!["lever:arch-guard".to_string()],
            ..Default::default()
        },
    );
    map.insert(
        "review".to_string(),
        PlaybookConfig {
            preferred_impl_tier: Some(WorkerTier::Standard),
            preferred_review_worker: Some("reviewer".to_string()),
            force_worktree: Some(false),
            run_adversarial: Some(false),
            read_only: Some(true),
            ..Default::default()
        },
    );
    map
}

fn default_playbook_name() -> String {
    "feature".to_string()
}

fn default_max_parallel_tasks() -> u32 {
    3
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrchestrationConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_playbook_name")]
    pub default_playbook: String,
    #[serde(default = "default_true")]
    pub auto_inject_hint_in_brief: bool,
    #[serde(default)]
    pub default_escalation_policy: EscalationPolicy,
    #[serde(default = "default_max_parallel_tasks")]
    pub max_parallel_tasks: u32,
    #[serde(default)]
    pub external_skill_path: Option<String>,
    #[serde(default)]
    pub custom_rules: Vec<String>,
    #[serde(default)]
    pub playbooks: HashMap<String, PlaybookConfig>,
}

impl Default for OrchestrationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            default_playbook: default_playbook_name(),
            auto_inject_hint_in_brief: true,
            default_escalation_policy: EscalationPolicy::default(),
            max_parallel_tasks: default_max_parallel_tasks(),
            external_skill_path: None,
            custom_rules: Vec::new(),
            playbooks: HashMap::new(),
        }
    }
}

impl OrchestrationConfig {
    /// Built-in playbooks merged with user playbooks (user keys override field by field).
    pub fn effective_playbooks(&self) -> HashMap<String, PlaybookConfig> {
        let mut merged = builtin_playbooks();
        for (key, user_pb) in &self.playbooks {
            let existing_key = merged
                .keys()
                .find(|k| k.eq_ignore_ascii_case(key))
                .cloned();
            match existing_key {
                Some(k) => {
                    let base = merged.remove(&k).unwrap_or_default();
                    merged.insert(key.clone(), user_pb.overlay_on(&base));
                }
                None => {
                    merged.insert(key.clone(), user_pb.clone());
                }
            }
        }
        merged
    }

    /// Resolve a playbook by name (case-insensitive) from the effective set.
    pub fn resolve_playbook(&self, name: &str) -> Option<(String, PlaybookConfig)> {
        let target = name.trim();
        if target.is_empty() {
            return None;
        }
        let merged = self.effective_playbooks();
        if let Some(pb) = merged.get(target) {
            return Some((target.to_string(), pb.clone()));
        }
        merged
            .into_iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(target))
    }
}

/// Phase of the Core orchestration state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OrchestrationPhase {
    Orient,
    Plan,
    Execute,
    Verify,
    Escalating,
    Adversarial,
    Decision,
    AwaitingApproval,
    ReadyToLand,
    Failed,
    Cancelled,
}

impl OrchestrationPhase {
    /// Phases where the engine has stopped and waits for the user (or is done).
    pub fn is_stopped(self) -> bool {
        matches!(
            self,
            OrchestrationPhase::AwaitingApproval
                | OrchestrationPhase::ReadyToLand
                | OrchestrationPhase::Failed
                | OrchestrationPhase::Cancelled
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            OrchestrationPhase::Orient => "orient",
            OrchestrationPhase::Plan => "plan",
            OrchestrationPhase::Execute => "execute",
            OrchestrationPhase::Verify => "verify",
            OrchestrationPhase::Escalating => "escalating",
            OrchestrationPhase::Adversarial => "adversarial",
            OrchestrationPhase::Decision => "decision",
            OrchestrationPhase::AwaitingApproval => "awaiting_approval",
            OrchestrationPhase::ReadyToLand => "ready_to_land",
            OrchestrationPhase::Failed => "failed",
            OrchestrationPhase::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestrationPhaseRecord {
    pub phase: OrchestrationPhase,
    pub entered_at: DateTime<Utc>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrchestrationSubtaskStatus {
    Pending,
    Running,
    Verified,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestrationAttempt {
    pub worker_id: String,
    pub tier: WorkerTier,
    #[serde(default)]
    pub job_id: Option<String>,
    #[serde(default)]
    pub race_id: Option<String>,
    pub status: String,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestrationSubtask {
    pub subtask_id: String,
    pub task: String,
    #[serde(default)]
    pub related_path: Option<String>,
    pub status: OrchestrationSubtaskStatus,
    #[serde(default)]
    pub worker_id: Option<String>,
    #[serde(default)]
    pub tier: Option<WorkerTier>,
    #[serde(default)]
    pub job_id: Option<String>,
    #[serde(default)]
    pub race_id: Option<String>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub branch_name: Option<String>,
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub diff_stat: Option<DiffStat>,
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub attempts: Vec<OrchestrationAttempt>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestrationLeverResult {
    pub lever_id: String,
    pub passed: bool,
    #[serde(default)]
    pub skipped: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestrationRun {
    pub run_id: String,
    pub goal: String,
    pub playbook: String,
    pub mode: ExecutionMode,
    pub escalation_policy: EscalationPolicy,
    pub phase: OrchestrationPhase,
    #[serde(default)]
    pub history: Vec<OrchestrationPhaseRecord>,
    #[serde(default)]
    pub subtasks: Vec<OrchestrationSubtask>,
    #[serde(default)]
    pub focus_paths: Vec<String>,
    #[serde(default)]
    pub verify_cmd: Option<String>,
    #[serde(default)]
    pub acceptance_criteria: Option<String>,
    #[serde(default)]
    pub requested_by: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub orient_summary: Option<String>,
    #[serde(default)]
    pub lever_plan: Vec<String>,
    #[serde(default)]
    pub lever_results: Vec<OrchestrationLeverResult>,
    #[serde(default)]
    pub adversarial_result: Option<AdversarialGateResult>,
    #[serde(default)]
    pub decision_summary: Option<DecisionSummary>,
    #[serde(default)]
    pub preflight: Option<serde_json::Value>,
    /// Markdown plan handed back to the calling agent when no worker can execute it.
    #[serde(default)]
    pub agent_handoff: Option<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub lease_ids: Vec<String>,
    #[serde(default)]
    pub board_message_id: Option<u64>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub approved: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, Default)]
pub struct OrchestrationSubtaskInput {
    /// Subtask instruction for a worker.
    pub task: String,
    /// Optional primary file for this subtask.
    #[serde(default)]
    pub related_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, Default)]
pub struct OrchestrationRunRequest {
    /// The overall goal of the run.
    pub goal: String,
    /// Playbook key: feature | bugfix | refactor | review | custom. Inferred from the goal when omitted.
    #[serde(default)]
    pub task_type: Option<String>,
    /// Execution mode override: single | parallel_subtasks | race.
    #[serde(default)]
    pub mode: Option<ExecutionMode>,
    /// Optional explicit subtasks (otherwise the goal is one subtask).
    #[serde(default)]
    pub subtasks: Vec<OrchestrationSubtaskInput>,
    /// Files or directories to orient on and lease.
    #[serde(default)]
    pub focus_paths: Vec<String>,
    /// Verification command run after each worker attempt.
    #[serde(default)]
    pub verify_cmd: Option<String>,
    /// Acceptance criteria appended to every worker task.
    #[serde(default)]
    pub acceptance_criteria: Option<String>,
    /// Wait for the run to reach a stop phase (default true).
    #[serde(default)]
    pub wait_for_result: Option<bool>,
    #[serde(default)]
    pub requested_by: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OrchestrationAction {
    Approve,
    Retry,
    Escalate,
    Cancel,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OrchestrationActionRequest {
    pub action: OrchestrationAction,
    #[serde(default)]
    pub note: Option<String>,
    /// Wait for a retry/escalate to finish (default true).
    #[serde(default)]
    pub wait_for_result: Option<bool>,
}

fn default_thrashing_threshold() -> u32 {
    3
}

fn default_thrashing_window_min() -> u64 {
    10
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThrashingTriggerConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_thrashing_threshold")]
    pub failure_threshold: u32,
    #[serde(default = "default_thrashing_window_min")]
    pub window_min: u64,
}

impl Default for ThrashingTriggerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            failure_threshold: default_thrashing_threshold(),
            window_min: default_thrashing_window_min(),
        }
    }
}

fn default_post_milestone_min_diff() -> u32 {
    40
}

fn default_post_milestone_idle_sec() -> u64 {
    120
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostMilestoneTriggerConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_post_milestone_min_diff")]
    pub min_diff_lines: u32,
    #[serde(default = "default_post_milestone_idle_sec")]
    pub idle_after_sec: u64,
}

impl Default for PostMilestoneTriggerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_diff_lines: default_post_milestone_min_diff(),
            idle_after_sec: default_post_milestone_idle_sec(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HygieneAlertTriggerConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for HygieneAlertTriggerConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

fn default_away_threshold_hours() -> u64 {
    4
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeBackTriggerConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_away_threshold_hours")]
    pub away_threshold_hours: u64,
}

impl Default for WelcomeBackTriggerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            away_threshold_hours: default_away_threshold_hours(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ProactiveTriggersConfig {
    #[serde(default)]
    pub thrashing: ThrashingTriggerConfig,
    #[serde(default)]
    pub post_milestone: PostMilestoneTriggerConfig,
    #[serde(default)]
    pub hygiene_alert: HygieneAlertTriggerConfig,
    #[serde(default)]
    pub welcome_back: WelcomeBackTriggerConfig,
}

fn default_prompt_lang() -> String {
    "en".to_string()
}

fn default_focus_guard_sec() -> u64 {
    45
}

fn default_max_per_hour() -> u32 {
    3
}

fn default_cooldown_min() -> u64 {
    60
}

fn default_max_prompt_chars() -> usize {
    350
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProactiveConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_librarian_worker_id")]
    pub worker_id: String,
    #[serde(default = "default_prompt_lang")]
    pub prompt_language: String,
    #[serde(default = "default_focus_guard_sec")]
    pub focus_guard_sec: u64,
    #[serde(default = "default_max_per_hour")]
    pub max_per_hour: u32,
    #[serde(default = "default_cooldown_min")]
    pub topic_cooldown_min: u64,
    #[serde(default = "default_max_prompt_chars")]
    pub max_prompt_chars: usize,
    #[serde(default)]
    pub triggers: ProactiveTriggersConfig,
}

impl Default for ProactiveConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            worker_id: default_librarian_worker_id(),
            prompt_language: default_prompt_lang(),
            focus_guard_sec: default_focus_guard_sec(),
            max_per_hour: default_max_per_hour(),
            topic_cooldown_min: default_cooldown_min(),
            max_prompt_chars: default_max_prompt_chars(),
            triggers: ProactiveTriggersConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PulseRequest {
    pub agent_id: String,
    #[serde(default)]
    pub agent_name: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    pub action: PulseAction,
    pub path: String,
    pub start_line: u32,
    #[serde(default)]
    pub end_line: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunCommandRequest {
    #[serde(default)]
    pub widget_id: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    pub command: String,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub inputs: Option<HashMap<String, serde_json::Value>>,
    #[serde(default)]
    pub destructive: Option<bool>,
    #[serde(default)]
    pub confirmed: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardMessage {
    pub id: u64,
    pub timestamp: DateTime<Utc>,
    pub from_agent: String,
    pub from_agent_name: Option<String>,
    pub from_agent_color: Option<String>,
    pub from_agent_avatar: Option<String>,
    pub to_agent: Option<String>,
    pub content: String,
    pub related_path: Option<String>,
    #[serde(default)]
    pub metadata: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardPostRequest {
    #[serde(default)]
    pub from_agent: Option<String>,
    #[serde(default)]
    pub to_agent: Option<String>,
    pub content: String,
    #[serde(default)]
    pub related_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrajectoryKind {
    Read,
    Edit,
    Open,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrajectoryEvent {
    pub id: u64,
    pub timestamp: DateTime<Utc>,
    pub agent_id: String,
    pub agent_name: String,
    pub agent_color: String,
    pub agent_avatar: String,
    pub kind: TrajectoryKind,
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub title: Option<String>,
    pub symbol_name: Option<String>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub branch_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QaContext {
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub snippet: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QaStatus {
    Streaming,
    Done,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QaEntry {
    pub id: String,
    pub created_at: DateTime<Utc>,
    pub project_path: String,
    pub question: String,
    pub answer: String,
    pub responder: String,
    #[serde(default)]
    pub responder_name: Option<String>,
    #[serde(default)]
    pub responder_avatar: Option<String>,
    #[serde(default)]
    pub responder_color: Option<String>,
    #[serde(default)]
    pub context: Option<QaContext>,
    #[serde(default)]
    pub pinned: bool,
    pub status: QaStatus,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AskRequest {
    pub question: String,
    #[serde(default)]
    pub worker_id: Option<String>,
    #[serde(default)]
    pub context: Option<QaContext>,
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinQaRequest {
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwitchWorkspaceRequest {
    pub workspace_root: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEntry {
    pub id: String,
    pub name: String,
    pub root_path: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub hidden: bool,
    pub last_active_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ProjectRegistry {
    #[serde(default)]
    pub active_project_id: Option<String>,
    #[serde(default)]
    pub projects: Vec<ProjectEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectAgentBadge {
    pub id: String,
    pub name: String,
    pub avatar: String,
    pub color: String,
    pub status: AgentStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectView {
    pub id: String,
    pub name: String,
    pub root_path: String,
    pub pinned: bool,
    pub hidden: bool,
    pub last_active_at: DateTime<Utc>,
    pub is_active: bool,
    #[serde(default)]
    pub active_agents: Vec<ProjectAgentBadge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ProjectRegistrySnapshot {
    #[serde(default)]
    pub active_project_id: Option<String>,
    #[serde(default)]
    pub projects: Vec<ProjectView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwitchProjectRequest {
    pub project_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinProjectRequest {
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HideProjectRequest {
    pub hidden: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub path: String,
    pub kind: String,
    pub hash: String,
    pub line_count: u32,
    #[serde(default)]
    pub headers: Vec<String>,
    #[serde(default)]
    pub links: Vec<String>,
    #[serde(default)]
    pub symbols: Vec<String>,
    #[serde(default)]
    pub arch_status: Option<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogSnapshot {
    pub workspace_root: String,
    pub updated_at: DateTime<Utc>,
    pub total_files: usize,
    #[serde(default)]
    pub entries: Vec<CatalogEntry>,
    #[serde(default)]
    pub top_dirs: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResearchStatus {
    Draft,
    Active,
    Superseded,
    Archived,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchDoc {
    pub path: String,
    pub slug: String,
    pub topic: String,
    pub status: ResearchStatus,
    pub researched_at: String,
    pub expires_after_days: u32,
    #[serde(default)]
    pub related_paths: Vec<String>,
    #[serde(default)]
    pub related_deps: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub decision: Option<String>,
    #[serde(default)]
    pub superseded_by: Option<String>,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub is_stale: bool,
    #[serde(default)]
    pub stale_reason: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BriefPointer {
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    #[serde(default)]
    pub symbol_name: Option<String>,
    pub reason: String,
    #[serde(default)]
    pub arch_status: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BriefingPackage {
    pub task: String,
    pub max_tokens: u32,
    /// Semantic Tree Graph L2/L1 summaries relevant to the task (opt-in via `semantic_graph`).
    #[serde(default)]
    pub semantic_context: Vec<SemanticBriefEntry>,
    #[serde(default)]
    pub pointers: Vec<BriefPointer>,
    #[serde(default)]
    pub doc_sections: Vec<serde_json::Value>,
    #[serde(default)]
    pub research: Vec<ResearchDoc>,
    pub active_context: serde_json::Value,
    pub arch_guard: serde_json::Value,
    #[serde(default)]
    pub legacy_warnings: Vec<String>,
    #[serde(default)]
    pub canonical_refs: Vec<CanonicalRule>,
    #[serde(default)]
    pub excluded_candidates: Vec<String>,
    #[serde(default)]
    pub top_dirs: Vec<String>,
    #[serde(default)]
    pub orchestration_hint: Option<String>,
    #[serde(default)]
    pub taste_rules: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TidyMove {
    pub from: String,
    pub to: String,
    pub reason: String,
    #[serde(default)]
    pub affected_refs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TidyPlan {
    pub plan_id: String,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub moves: Vec<TidyMove>,
    pub estimated_blast_radius: u32,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditReport {
    pub target: String,
    #[serde(default)]
    pub broken_links: Vec<serde_json::Value>,
    #[serde(default)]
    pub stale_research: Vec<ResearchDoc>,
    #[serde(default)]
    pub debt_hotspots: Vec<serde_json::Value>,
    #[serde(default)]
    pub tidy_plan: Option<TidyPlan>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchGuardViolation {
    pub rule: String,
    pub path: String,
    pub detail: String,
    #[serde(default)]
    pub prefer_instead: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchGuardReport {
    pub passed: bool,
    #[serde(default)]
    pub violations: Vec<ArchGuardViolation>,
    pub summary: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LeaseMode {
    Read,
    Write,
    Exclusive,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceLease {
    pub lease_id: String,
    pub resource: String,
    pub agent_id: String,
    pub agent_name: String,
    pub agent_avatar: String,
    pub agent_color: String,
    pub mode: LeaseMode,
    pub acquired_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimStatus {
    Granted,
    Denied,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimRequest {
    #[serde(default)]
    pub agent_id: Option<String>,
    pub resource: String,
    pub mode: LeaseMode,
    #[serde(default)]
    pub ttl_sec: Option<u64>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimResponse {
    pub status: ClaimStatus,
    #[serde(default)]
    pub lease: Option<ResourceLease>,
    #[serde(default)]
    pub held_by: Option<String>,
    #[serde(default)]
    pub expires_in_sec: Option<i64>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProactiveTriggerId {
    Thrashing,
    PostMilestone,
    HygieneAlert,
    WelcomeBack,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProactivePromptRecord {
    pub id: String,
    pub trigger_id: ProactiveTriggerId,
    pub headline: String,
    pub prompt_text: String,
    #[serde(default)]
    pub related_paths: Vec<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProactiveStatus {
    pub enabled: bool,
    #[serde(default)]
    pub snoozed_until: Option<DateTime<Utc>>,
    #[serde(default)]
    pub muted_triggers: Vec<ProactiveTriggerId>,
    pub hourly_count: u32,
    pub max_per_hour: u32,
    #[serde(default)]
    pub recent_prompts: Vec<ProactivePromptRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProactiveRuntimeState {
    #[serde(default)]
    pub snoozed_until: Option<DateTime<Utc>>,
    #[serde(default)]
    pub muted_triggers: Vec<ProactiveTriggerId>,
    #[serde(default)]
    pub prompt_timestamps: Vec<DateTime<Utc>>,
    #[serde(default)]
    pub topic_last_prompted: HashMap<String, DateTime<Utc>>,
    #[serde(default)]
    pub recent_prompts: Vec<ProactivePromptRecord>,
    #[serde(default)]
    pub last_user_activity_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    Open,
    Resolved,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewItem {
    pub id: String,
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub snippet: Option<String>,
    pub comment: String,
    pub branch_name: Option<String>,
    pub worktree_path: Option<String>,
    pub job_id: Option<String>,
    pub status: ReviewStatus,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub resolved_by: Option<String>,
    pub resolution_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateReviewRequest {
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub snippet: Option<String>,
    pub comment: String,
    pub branch_name: Option<String>,
    pub worktree_path: Option<String>,
    pub job_id: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReviewFilter {
    #[default]
    Open,
    All,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ReviewQuery {
    #[serde(default)]
    pub status: ReviewFilter,
    pub path: Option<String>,
    pub job_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct ResolveReviewsRequest {
    pub ids: Vec<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveReviewRequest {
    pub resolved_by: Option<String>,
    pub resolution_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubStateSnapshot {
    pub workspace_root: String,
    pub hub_port: u16,
    pub agents: Vec<AgentSession>,
    pub history: Vec<CodeLocation>,
    pub active_location: Option<CodeLocation>,
    pub pulses: Vec<PulseCursor>,
    pub notes: HashMap<String, Vec<InlineNote>>,
    pub diffs: HashMap<String, Vec<LineDiff>>,
    #[serde(default)]
    pub worktree_diffs: HashMap<String, HashMap<String, Vec<LineDiff>>>,
    pub active_branch: Option<BranchGraph>,
    pub widgets: Vec<BurstWidget>,
    pub streams: Vec<StreamRun>,
    #[serde(default)]
    pub board: Vec<BoardMessage>,
    #[serde(default)]
    pub reviews: Vec<ReviewItem>,
    #[serde(default)]
    pub trajectory: Vec<TrajectoryEvent>,
    #[serde(default)]
    pub worker_pool: WorkerPoolSnapshot,
    #[serde(default)]
    pub qa_history: Vec<QaEntry>,
    #[serde(default)]
    pub leases: Vec<ResourceLease>,
    #[serde(default)]
    pub proactive_status: Option<ProactiveStatus>,
    #[serde(default)]
    pub active_playbook: Option<String>,
    #[serde(default)]
    pub project_registry: ProjectRegistrySnapshot,
    #[serde(default)]
    pub races: Vec<RaceSession>,
    #[serde(default)]
    pub orchestration_runs: Vec<OrchestrationRun>,
    #[serde(default)]
    pub taste_rules: Vec<TasteRule>,
    #[serde(default)]
    pub speculative_inbox: Vec<SpeculativeItem>,
    #[serde(default)]
    pub cost_savings: CostSavingsReport,
    pub config: PineburstConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum HubEvent {
    AgentUpdated(AgentSession),
    LocationOpened {
        location: CodeLocation,
        focus: bool,
    },
    PulseUpdated(PulseCursor),
    FileDiffUpdated {
        path: String,
        diffs: Vec<LineDiff>,
    },
    WorktreeUpdated {
        worktree_path: String,
        status: WorktreeLandStatus,
        job_id: Option<String>,
    },
    WorktreeDiffUpdated {
        worktree_path: String,
        path: String,
        diffs: Vec<LineDiff>,
    },
    BranchUpdated(BranchGraph),
    SemanticGraphUpdated(SemanticGraphProgress),
    BurstUpdated(BurstWidget),
    BurstRemoved {
        widget_id: String,
    },
    StreamStarted(StreamRun),
    StreamChunk(StreamChunk),
    StreamFinished {
        run_id: String,
        status: StreamStatus,
        exit_code: Option<i32>,
        finished_at: DateTime<Utc>,
    },
    BoardPosted(BoardMessage),
    BoardMessageUpdated(BoardMessage),
    ReviewsUpdated(Vec<ReviewItem>),
    TrajectoryRecorded(TrajectoryEvent),
    ConfigUpdated(PineburstConfig),
    WorkerPoolUpdated(WorkerPoolSnapshot),
    WorkerJobUpdated(WorkerJob),
    AskStarted(QaEntry),
    AskChunk {
        id: String,
        chunk: String,
    },
    AskFinished(QaEntry),
    AskDeleted {
        id: String,
    },
    WorkspaceChanged {
        workspace_root: String,
    },
    LeasesUpdated(Vec<ResourceLease>),
    ProactiveStatusUpdated(ProactiveStatus),
    CatalogUpdated(CatalogSnapshot),
    ProjectRegistryUpdated(ProjectRegistrySnapshot),
    RaceUpdated(RaceSession),
    TasteRulesUpdated(Vec<TasteRule>),
    SpeculativeInboxUpdated(Vec<SpeculativeItem>),
    CostSavingsUpdated(CostSavingsReport),
    OrchestrationUpdated(OrchestrationRun),
}

// ============================================================================
// Pineburst v2.0 (Project Seatbelt) Config & Engine Models
// ============================================================================

fn default_breaker_worker_id() -> String {
    "codex-reviewer".to_string()
}

fn default_max_adversarial_rounds() -> u32 {
    2
}

fn default_min_diff_lines_to_trigger() -> u32 {
    15
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdversarialGateConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub require_different_model_family: bool,
    #[serde(default = "default_breaker_worker_id")]
    pub breaker_worker_id: String,
    #[serde(default = "default_max_adversarial_rounds")]
    pub max_adversarial_rounds: u32,
    #[serde(default = "default_min_diff_lines_to_trigger")]
    pub min_diff_lines_to_trigger: u32,
}

impl Default for AdversarialGateConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            require_different_model_family: true,
            breaker_worker_id: default_breaker_worker_id(),
            max_adversarial_rounds: default_max_adversarial_rounds(),
            min_diff_lines_to_trigger: default_min_diff_lines_to_trigger(),
        }
    }
}

fn default_taste_share_path() -> String {
    ".pineburst/taste.yaml".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TasteCompilerConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub auto_extract_from_reviews: bool,
    #[serde(default = "default_true")]
    pub require_approval_for_new_rules: bool,
    #[serde(default = "default_taste_share_path")]
    pub share_in_repo_path: String,
}

impl Default for TasteCompilerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_extract_from_reviews: true,
            require_approval_for_new_rules: true,
            share_in_repo_path: default_taste_share_path(),
        }
    }
}

fn default_speculative_allowed_tiers() -> Vec<WorkerTier> {
    vec![WorkerTier::Fast]
}

fn default_speculative_daily_budget() -> f64 {
    2.0
}

fn default_speculative_triggers() -> Vec<String> {
    vec![
        "test_failure".to_string(),
        "todo_pine".to_string(),
        "assigned_issue".to_string(),
    ]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeculativeConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_speculative_allowed_tiers")]
    pub allowed_tiers: Vec<WorkerTier>,
    #[serde(default = "default_speculative_daily_budget")]
    pub daily_budget_usd: f64,
    #[serde(default = "default_speculative_triggers")]
    pub triggers: Vec<String>,
}

impl Default for SpeculativeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            allowed_tiers: default_speculative_allowed_tiers(),
            daily_budget_usd: default_speculative_daily_budget(),
            triggers: default_speculative_triggers(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrReceiptConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub include_breaker_summary: bool,
    #[serde(default = "default_true")]
    pub include_blast_radius: bool,
}

impl Default for PrReceiptConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            include_breaker_summary: true,
            include_blast_radius: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CostRouterConfig {
    #[serde(default = "default_true")]
    pub auto_downgrade_retries_to_fast: bool,
    #[serde(default = "default_true")]
    pub track_estimated_savings: bool,
}

impl Default for CostRouterConfig {
    fn default() -> Self {
        Self {
            auto_downgrade_retries_to_fast: true,
            track_estimated_savings: true,
        }
    }
}

// --- Engine 1: Behavioral Proof & Decision Surface ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DecisionSeverity {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct KeyDecision {
    pub id: String,
    pub title: String,
    pub category: String,
    pub impact: String,
    pub severity: DecisionSeverity,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub irreversible: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProofArtifactKind {
    TestRun,
    CommandOutput,
    DiffSnapshot,
    AdversarialGate,
    ArchitectureGuard,
    UiSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BehaviorProof {
    pub kind: ProofArtifactKind,
    pub title: String,
    pub passed: bool,
    #[serde(default)]
    pub command: Option<String>,
    pub summary: String,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub before_snapshot: Option<String>,
    #[serde(default)]
    pub after_snapshot: Option<String>,
    #[serde(default)]
    pub metrics: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecisionSummary {
    #[serde(default)]
    pub job_id: Option<String>,
    #[serde(default)]
    pub worker_id: Option<String>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub branch_name: Option<String>,
    pub headline: String,
    #[serde(default)]
    pub top_decisions: Vec<KeyDecision>,
    #[serde(default)]
    pub proofs: Vec<BehaviorProof>,
    pub diff_stat: DiffStat,
    #[serde(default)]
    pub changed_files: Vec<String>,
    pub verified: bool,
    pub battle_tested: bool,
    #[serde(default)]
    pub adversarial_result: Option<AdversarialGateResult>,
    #[serde(default)]
    pub arch_guard_violations: u32,
    pub generated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DecisionCardRequest {
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub job_id: Option<String>,
    #[serde(default)]
    pub worker_id: Option<String>,
}

// --- Engine 2: Cross-Model Adversarial Verification & Best-of-N Race ---

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AdversarialFinding {
    pub title: String,
    pub severity: DecisionSeverity,
    pub category: String,
    pub detail: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub repro_test: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdversarialGateResult {
    pub status: String, // "battle_tested" | "attack_found" | "skipped" | "error"
    pub builder_worker_id: String,
    pub builder_family: String,
    #[serde(default)]
    pub breaker_worker_id: Option<String>,
    #[serde(default)]
    pub breaker_family: Option<String>,
    pub rounds_executed: u32,
    pub survived: bool,
    pub survival_score: u32, // 0..=100
    #[serde(default)]
    pub findings: Vec<AdversarialFinding>,
    pub summary: String,
    pub evaluated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AdversarialVerifyRequest {
    pub worktree_path: String,
    #[serde(default)]
    pub builder_worker_id: Option<String>,
    #[serde(default)]
    pub breaker_worker_id: Option<String>,
    #[serde(default)]
    pub job_id: Option<String>,
    #[serde(default)]
    pub max_rounds: Option<u32>,
    #[serde(default)]
    pub force: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RaceSessionStatus {
    Running,
    Completed,
    WinnerSelected,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RaceCandidateScore {
    pub worker_id: String,
    pub worker_name: String,
    pub model_family: String,
    pub tier: WorkerTier,
    #[serde(default)]
    pub job_id: Option<String>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub branch_name: Option<String>,
    pub status: String,
    pub verified: bool,
    pub battle_tested: bool,
    pub breaker_survival_score: u32,
    pub diff_stat: DiffStat,
    pub arch_guard_violations: u32,
    pub duration_ms: u64,
    pub estimated_cost_usd: f64,
    pub composite_score: f64,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub decision_summary: Option<DecisionSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RaceSession {
    pub race_id: String,
    pub goal: String,
    #[serde(default)]
    pub related_path: Option<String>,
    pub status: RaceSessionStatus,
    pub started_at: DateTime<Utc>,
    #[serde(default)]
    pub finished_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub winner_worker_id: Option<String>,
    #[serde(default)]
    pub candidates: Vec<RaceCandidateScore>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RaceDispatchRequest {
    pub goal: String,
    #[serde(default)]
    pub worker_ids: Vec<String>,
    #[serde(default)]
    pub related_path: Option<String>,
    #[serde(default)]
    pub verify_cmd: Option<String>,
    #[serde(default)]
    pub run_adversarial: Option<bool>,
    #[serde(default)]
    pub wait_for_result: Option<bool>,
    /// Force every racer into its own git worktree.
    #[serde(default)]
    pub force_worktree: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RaceSelectWinnerRequest {
    pub worker_id: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub cleanup_losers: Option<bool>,
    #[serde(default)]
    pub land_winner: Option<bool>,
    #[serde(default)]
    pub land_mode: Option<WorktreeLandMode>,
    #[serde(default)]
    pub commit_message: Option<String>,
}

// --- Engine 3: Taste & Memory Compiler ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TasteSignalKind {
    ReviewComment,
    DirectEditDiff,
    RaceSelection,
    WorktreeRejected,
    DestructiveDenied,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TasteSignal {
    pub id: String,
    pub kind: TasteSignalKind,
    pub summary: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub snippet: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TasteRuleScope {
    Repo,
    Global,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TasteRuleStatus {
    Pending,
    Approved,
    Dismissed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TasteRule {
    pub id: String,
    pub title: String,
    pub instruction: String,
    pub rationale: String,
    pub scope: TasteRuleScope,
    pub status: TasteRuleStatus,
    pub confidence: f32,
    pub evidence_count: u32,
    #[serde(default)]
    pub source_signals: Vec<String>,
    #[serde(default)]
    pub do_not_mimic_pattern: Option<String>,
    #[serde(default)]
    pub prefer_instead: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TasteCompileReport {
    pub signals_analyzed: usize,
    pub newly_proposed: Vec<TasteRule>,
    pub all_rules: Vec<TasteRule>,
    pub draft_markdown_path: String,
    pub repo_yaml_path: String,
    pub global_yaml_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TasteRuleDecisionRequest {
    pub approve: bool,
    #[serde(default)]
    pub scope: Option<TasteRuleScope>,
    #[serde(default)]
    pub add_to_arch_guard: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RecordTasteSignalRequest {
    pub kind: TasteSignalKind,
    pub summary: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub snippet: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

// --- Engine 4: Speculative Background Execution & Cost Router ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpeculativeTriggerKind {
    TestFailure,
    TodoPine,
    AssignedIssue,
    Thrashing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeculativeStatus {
    Running,
    Ready,
    Landed,
    Discarded,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeculativeItem {
    pub id: String,
    pub trigger: SpeculativeTriggerKind,
    pub title: String,
    pub summary: String,
    #[serde(default)]
    pub source_ref: Option<String>,
    pub worktree_path: String,
    #[serde(default)]
    pub branch_name: Option<String>,
    pub worker_id: String,
    #[serde(default)]
    pub job_id: Option<String>,
    pub status: SpeculativeStatus,
    pub verified: bool,
    pub battle_tested: bool,
    pub estimated_cost_usd: f64,
    #[serde(default)]
    pub decision_summary: Option<DecisionSummary>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TriggerSpeculativeRequest {
    pub trigger: SpeculativeTriggerKind,
    pub title: String,
    pub task: String,
    #[serde(default)]
    pub source_ref: Option<String>,
    #[serde(default)]
    pub related_path: Option<String>,
    #[serde(default)]
    pub verify_cmd: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostSavingsReport {
    pub total_routed_tasks: u32,
    pub fast_downgraded_retries: u32,
    pub estimated_saved_usd: f64,
    pub estimated_saved_hours: f64,
    pub daily_speculative_spent_usd: f64,
    pub daily_speculative_budget_usd: f64,
    pub remaining_speculative_budget_usd: f64,
    pub updated_at: DateTime<Utc>,
}

impl Default for CostSavingsReport {
    fn default() -> Self {
        Self {
            total_routed_tasks: 0,
            fast_downgraded_retries: 0,
            estimated_saved_usd: 0.0,
            estimated_saved_hours: 0.0,
            daily_speculative_spent_usd: 0.0,
            daily_speculative_budget_usd: default_speculative_daily_budget(),
            remaining_speculative_budget_usd: default_speculative_daily_budget(),
            updated_at: Utc::now(),
        }
    }
}

// ============================================================================
// Semantic Tree Graph (compound L1–L3 natural-language layer over Branch L0)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SemanticLevel {
    /// Minimal behavior unit: entry/public symbol plus exclusively-owned helpers.
    L1,
    /// Feature block: call-dense group of L1 nodes (may cross file boundaries).
    L2,
    /// Area / domain: top-level subsystem grouping L2 blocks.
    L3,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SymbolEvidence {
    pub symbol_id: String,
    pub symbol_name: String,
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticNode {
    pub id: String,
    pub level: SemanticLevel,
    pub label: String,
    pub summary: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub children_ids: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<SymbolEvidence>,
    #[serde(default)]
    pub collapsed_utils: Vec<String>,
    pub content_hash: String,
    #[serde(default)]
    pub is_stale: bool,
    #[serde(default)]
    pub shared_callers_count: u32,
    /// Who produced `label`/`summary`: `"heuristic"`, `"worker:<id>"`, or `"external"`.
    #[serde(default = "default_label_source")]
    pub label_source: String,
}

fn default_label_source() -> String {
    "heuristic".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticEdge {
    pub id: String,
    pub level: SemanticLevel,
    pub source: String,
    pub target: String,
    #[serde(default)]
    pub label: Option<String>,
    pub weight: u32,
    #[serde(default)]
    pub underlying_edges: Vec<String>,
}

/// A shared pure helper folded out of the tree by Utility Collapse.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticUtility {
    pub evidence: SymbolEvidence,
    pub fan_in: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticGraph {
    pub version: u32,
    pub scope: String,
    pub generated_at: String,
    pub summarizer: String,
    pub nodes: Vec<SemanticNode>,
    pub edges: Vec<SemanticEdge>,
    #[serde(default)]
    pub utilities: Vec<SemanticUtility>,
    #[serde(default)]
    pub files_scanned: u32,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticGraphProgress {
    pub scope: String,
    /// `"static"`, `"summarizing"`, `"done"`, `"stale"`, or `"error"`.
    pub phase: String,
    pub done: u32,
    pub total: u32,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub graph: Option<SemanticGraph>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticBriefEntry {
    pub node_id: String,
    pub level: SemanticLevel,
    pub label: String,
    pub summary: String,
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub is_stale: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SemanticTierRouting {
    #[default]
    Single,
    Tiered,
}

fn default_semantic_language() -> String {
    "ko".to_string()
}
fn default_semantic_max_depth() -> u32 {
    3
}
fn default_semantic_max_l1_lines() -> u32 {
    150
}
fn default_semantic_fan_in() -> u32 {
    6
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemanticGraphConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub worker_id: Option<String>,
    #[serde(default)]
    pub tier_routing: SemanticTierRouting,
    #[serde(default)]
    pub l2_worker_id: Option<String>,
    #[serde(default = "default_semantic_language")]
    pub language: String,
    #[serde(default = "default_semantic_max_depth")]
    pub max_depth: u32,
    #[serde(default = "default_semantic_max_l1_lines")]
    pub max_l1_lines: u32,
    #[serde(default = "default_semantic_fan_in")]
    pub utility_fan_in_threshold: u32,
    #[serde(default)]
    pub auto_refresh_on_save: bool,
    #[serde(default = "default_true")]
    pub include_in_brief: bool,
}

impl Default for SemanticGraphConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            worker_id: None,
            tier_routing: SemanticTierRouting::Single,
            l2_worker_id: None,
            language: default_semantic_language(),
            max_depth: default_semantic_max_depth(),
            max_l1_lines: default_semantic_max_l1_lines(),
            utility_fan_in_threshold: default_semantic_fan_in(),
            auto_refresh_on_save: false,
            include_in_brief: true,
        }
    }
}

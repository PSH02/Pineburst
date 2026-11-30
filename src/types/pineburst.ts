export type AgentStatus = "reading" | "editing" | "idle";

export interface AgentSession {
  id: string;
  name: string;
  color: string;
  avatar?: string;
  cwd: string | null;
  client_name: string | null;
  status: AgentStatus;
  last_seen: string;
  active_file: string | null;
  active_line: number | null;
  branch_name?: string | null;
  worktree_path?: string | null;
  is_worktree?: boolean;
}

export interface CodeLocation {
  path: string;
  start_line: number;
  end_line: number;
  title: string | null;
  note: string | null;
  agent_id: string;
  agent_name: string;
  agent_color: string;
  agent_avatar?: string | null;
  opened_at: string;
  worktree_path?: string | null;
  branch_name?: string | null;
}

export type PulseAction = "read" | "edit";

export interface PulseCursor {
  agent_id: string;
  agent_name: string;
  agent_color: string;
  agent_avatar?: string | null;
  action: PulseAction;
  path: string;
  start_line: number;
  end_line: number;
  updated_at: string;
  worktree_path?: string | null;
  branch_name?: string | null;
}

export type LineDiffKind = "added" | "modified" | "deleted";

export interface LineDiff {
  line: number;
  kind: LineDiffKind;
  old_text: string | null;
}

export interface InlineNote {
  id: string;
  path: string;
  start_line: number;
  end_line: number;
  title: string | null;
  note: string;
  agent_id: string;
  agent_name: string;
  agent_color: string;
  agent_avatar?: string | null;
  created_at: string;
  worktree_path?: string | null;
  branch_name?: string | null;
}

export interface FilePayload {
  path: string;
  content: string;
  language: string;
  diffs: LineDiff[];
  notes: InlineNote[];
  pulses: PulseCursor[];
  worktree_path?: string | null;
  branch_name?: string | null;
}

export interface BranchNode {
  id: string;
  label: string;
  kind: string;
  path: string;
  start_line: number;
  end_line: number;
  is_root: boolean;
  node_type?: string | null;
  arch_status?: string | null;
}

export interface BranchEdge {
  id: string;
  source: string;
  target: string;
  relation: string;
}

export interface BranchGraph {
  root_symbol: string;
  path: string;
  depth: number;
  source: string;
  nodes: BranchNode[];
  edges: BranchEdge[];
}

export type BurstScope = "agent" | "global";

export type BurstComponent =
  | {
      type: "button";
      id: string;
      label: string;
      command: string;
      destructive?: boolean;
      variant?: string | null;
      cwd?: string | null;
    }
  | {
      type: "checkbox";
      id: string;
      label: string;
      default_value?: boolean;
      description?: string | null;
    }
  | {
      type: "input";
      id: string;
      label: string;
      placeholder?: string | null;
      default_value?: string | null;
    }
  | {
      type: "select";
      id: string;
      label: string;
      options: string[];
      default_value?: string | null;
    }
  | {
      type: "text";
      id: string;
      content: string;
      variant?: string | null;
    }
  | {
      type: "badge";
      id: string;
      label: string;
      variant?: string | null;
    }
  | {
      type: "divider";
      id?: string | null;
      label?: string | null;
    }
  | {
      type: "ui_resource";
      id: string;
      uri: string;
      html?: string | null;
      height?: number | null;
    };

export type BurstWidgetKind = "lever" | "action";

export interface BurstWidget {
  widget_id: string;
  scope: BurstScope;
  agent_id: string | null;
  agent_name: string | null;
  title: string;
  components: BurstComponent[];
  ui_uri: string | null;
  ui_html: string | null;
  kind?: BurstWidgetKind;
  updated_at: string;
}

export type StreamStatus = "running" | "success" | "failed" | "cancelled";

export type StreamSource = "stdout" | "stderr" | "system";

export interface StreamChunk {
  run_id: string;
  stream: StreamSource;
  line: string;
  timestamp: string;
}

export interface StreamRun {
  run_id: string;
  widget_id: string | null;
  label: string;
  command: string;
  cwd: string | null;
  status: StreamStatus;
  exit_code: number | null;
  started_at: string;
  finished_at: string | null;
  chunks: StreamChunk[];
}

export interface BurstPreset {
  id: string;
  name: string;
  description?: string | null;
  scope: BurstScope;
  title: string;
  components: BurstComponent[];
  ui_uri?: string | null;
  ui_html?: string | null;
  kind?: BurstWidgetKind;
}

export interface LspServerConfig {
  command: string;
  args: string[];
}

export interface HooksConfig {
  enabled: boolean;
  auto_follow: boolean;
  destructive_patterns: string[];
}

export type WorkerRunnerConfig =
  | {
      type: "cli";
      command: string;
      args?: string[];
      cwd?: string | null;
    }
  | {
      type: "openai_compatible";
      base_url: string;
      model: string;
      api_key_env?: string | null;
      system_prompt?: string | null;
    };

export type WorkerTier = "heavy" | "standard" | "fast";

export interface WorkerConfig {
  id: string;
  display_name: string;
  role: string;
  fruit_icon?: string | null;
  enabled?: boolean;
  auto_worktree?: boolean;
  fallback_worker_id?: string | null;
  tier?: WorkerTier;
  model_family?: string | null;
  verify_cmd?: string | null;
  max_verify_retries?: number;
  max_diff_lines?: number | null;
  runner: WorkerRunnerConfig;
}

export interface WorkerPoolConfig {
  enabled: boolean;
  default_verify_cmd?: string | null;
  workers: WorkerConfig[];
}

export type WorkerStatus =
  | "standby"
  | "running"
  | "verifying"
  | "disabled"
  | "exhausted";

export interface WorkerView {
  id: string;
  display_name: string;
  role: string;
  fruit_icon?: string | null;
  enabled: boolean;
  auto_worktree: boolean;
  fallback_worker_id?: string | null;
  tier?: WorkerTier;
  model_family?: string | null;
  verify_cmd?: string | null;
  max_verify_retries?: number;
  max_diff_lines?: number | null;
  runner: WorkerRunnerConfig;
  status: WorkerStatus;
  color: string;
  avatar: string;
  active_job_id?: string | null;
  last_error?: string | null;
  last_run_at?: string | null;
  last_stream_id?: string | null;
  total_runs: number;
}

export interface DiffStat {
  files_changed: number;
  insertions: number;
  deletions: number;
  total_lines: number;
  blast_radius_warning: boolean;
  max_diff_lines?: number | null;
}

export type WorktreeLandMode = "squash_merge" | "apply_patch" | "push_pr";
export type WorktreeLandStatus = "ready" | "landed" | "discarded";

export interface WorktreePreflightRequest {
  worktree_path: string;
  worker_id?: string | null;
  job_id?: string | null;
}

export interface WorktreeAvailability {
  available: boolean;
  status: WorktreeLandStatus;
  worker_id: string | null;
  job_id: string | null;
  verified: boolean;
}

export interface WorktreePreflightResponse {
  worktree_path: string;
  source_branch: string;
  target_branch: string;
  target_dirty: boolean;
  target_dirty_files: string[];
  has_changes: boolean;
  ahead_commits: number;
  uncommitted_files: string[];
  changed_files: string[];
  protected_files_touched: string[];
  diff_stat: DiffStat;
  conflicts: string[];
  can_land_squash: boolean;
  can_land_patch: boolean;
  default_commit_message: string;
  warning: string | null;
  decision_summary?: DecisionSummary | null;
}

export interface WorktreeLandRequest extends WorktreePreflightRequest {
  mode: WorktreeLandMode;
  commit_message?: string | null;
  cleanup?: boolean;
  run_post_verify?: boolean;
  allow_dirty_target?: boolean;
  automerge?: boolean | null;
}

export interface WorktreeLandResponse {
  status: WorktreeLandStatus;
  mode: WorktreeLandMode;
  target_branch: string;
  landed_commit: string | null;
  pr_url?: string | null;
  cleaned_up: boolean;
  stream_run_id: string;
  post_verify_passed: boolean | null;
  post_verify_stream_id: string | null;
  message: string;
}

export interface WorktreeDiscardRequest extends WorktreePreflightRequest {
  delete_branch?: boolean;
}

export type WorkerJobStatus =
  | "running"
  | "verifying"
  | "verified"
  | "done"
  | "failed";

export interface WorkerJob {
  board_message_id?: number | null;
  land_status?: WorktreeLandStatus | null;
  job_id: string;
  worker_id: string;
  requested_by?: string | null;
  delegated_from?: string | null;
  task: string;
  related_path?: string | null;
  status: WorkerJobStatus;
  stream_run_id?: string | null;
  worktree_path?: string | null;
  branch_name?: string | null;
  summary?: string | null;
  error?: string | null;
  changed_files: string[];
  verified?: boolean;
  verify_cmd?: string | null;
  acceptance_criteria?: string | null;
  verify_attempts?: number;
  verify_output?: string | null;
  verify_stream_id?: string | null;
  diff_stat?: DiffStat | null;
  battle_tested?: boolean;
  adversarial_result?: AdversarialGateResult | null;
  decision_summary?: DecisionSummary | null;
  estimated_cost_usd?: number | null;
  routed_tier?: WorkerTier | null;
  race_id?: string | null;
  started_at: string;
  finished_at?: string | null;
}

export interface WorkerPoolSnapshot {
  enabled: boolean;
  default_verify_cmd?: string | null;
  workers: WorkerView[];
  jobs: WorkerJob[];
}

export interface AvailableWorkerInfo {
  id: string;
  display_name: string;
  role: string;
  fruit_icon?: string | null;
  status: WorkerStatus;
}

export interface DispatchWorkerRequest {
  worker_id: string;
  task: string;
  related_path?: string | null;
  wait_for_result?: boolean | null;
  requested_by?: string | null;
  verify_cmd?: string | null;
  acceptance_criteria?: string | null;
}

export interface DispatchWorkerResponse {
  status: string;
  worker_id: string;
  job_id?: string | null;
  stream_run_id?: string | null;
  delegated_to?: string | null;
  summary?: string | null;
  reason?: string | null;
  changed_files: string[];
  available_workers: AvailableWorkerInfo[];
  verified?: boolean | null;
  diff_stat?: DiffStat | null;
  verify_cmd?: string | null;
  verify_output?: string | null;
  verify_attempts?: number | null;
}

export interface RunLeverRequest {
  widget_id: string;
  button_id: string;
  inputs?: Record<string, unknown> | null;
  confirmed?: boolean | null;
}

export interface RunLeverResponse {
  widget_id: string;
  button_id: string;
  label: string;
  command: string;
  run_id: string;
  exit_code: number | null;
  passed: boolean;
  stdout: string;
  stderr: string;
  duration_ms: number;
}

export interface RerunVerifyRequest {
  verify_cmd?: string | null;
  worktree_path?: string | null;
  job_id?: string | null;
}

export interface WorkerTestResult {
  worker_id: string;
  ok: boolean;
  message: string;
  latency_ms?: number | null;
  http_status?: number | null;
}

export interface ToggleWorkerRequest {
  id?: string | null;
  enabled: boolean;
}

export interface TidyRulesConfig {
  max_moves_per_plan: number;
  require_worktree: boolean;
  require_verify_pass: boolean;
  require_approval?: boolean;
}

export interface LibrarianConfig {
  enabled: boolean;
  worker_id: string;
  doc_roots: string[];
  ignore_patterns: string[];
  default_brief_max_tokens: number;
  always_include_excluded_candidates: boolean;
  auto_inject_worker_brief: boolean;
  tidy_rules: TidyRulesConfig;
}

export interface ResearchConfig {
  root: string;
  default_expires_after_days: number;
  check_related_deps_staleness: boolean;
  include_in_brief: boolean;
}

export interface CanonicalRule {
  topic: string;
  path: string;
  note?: string | null;
}

export interface DoNotMimicRule {
  pattern: string;
  reason: string;
  prefer_instead: string;
}

export interface ForbiddenImportRule {
  from: string;
  to: string;
}

export interface ArchitectureGuardConfig {
  enabled: boolean;
  ratchet_diff_only: boolean;
  canonical: CanonicalRule[];
  do_not_mimic: DoNotMimicRule[];
  frozen_paths: string[];
  forbidden_imports: ForbiddenImportRule[];
  max_file_lines_on_growth: number;
}

export interface ResourceLimitConfig {
  max_concurrency: number;
}

export interface GatekeeperConfig {
  enabled: boolean;
  default_lease_ttl_sec: number;
  soft_lock_warning: boolean;
  protected_paths: string[];
  resource_limits: Record<string, ResourceLimitConfig>;
}

export type ExecutionMode = "single" | "parallel_subtasks" | "race";

export type EscalationPolicy = "retry_then_escalate" | "race_fallback" | "fail_fast";

export interface PlaybookConfig {
  mode?: ExecutionMode | null;
  preferred_impl_tier?: WorkerTier | null;
  preferred_review_worker?: string | null;
  require_doc_sync?: boolean | null;
  prefer_minimal_diff?: boolean | null;
  force_worktree?: boolean | null;
  run_adversarial?: boolean | null;
  required_levers?: string[];
  escalation_policy?: EscalationPolicy | null;
  max_diff_lines?: number | null;
  read_only?: boolean | null;
}

export interface OrchestrationConfig {
  enabled: boolean;
  default_playbook?: string;
  auto_inject_hint_in_brief: boolean;
  default_escalation_policy: EscalationPolicy;
  max_parallel_tasks?: number;
  external_skill_path?: string | null;
  custom_rules: string[];
  playbooks: Record<string, PlaybookConfig>;
}

export type OrchestrationPhase =
  | "orient"
  | "plan"
  | "execute"
  | "verify"
  | "escalating"
  | "adversarial"
  | "decision"
  | "awaiting_approval"
  | "ready_to_land"
  | "failed"
  | "cancelled";

export type OrchestrationSubtaskStatus =
  | "pending"
  | "running"
  | "verified"
  | "done"
  | "failed"
  | "cancelled";

export interface OrchestrationPhaseRecord {
  phase: OrchestrationPhase;
  entered_at: string;
  note?: string | null;
}

export interface OrchestrationAttempt {
  worker_id: string;
  tier: WorkerTier;
  job_id?: string | null;
  race_id?: string | null;
  status: string;
  reason?: string | null;
}

export interface OrchestrationSubtask {
  subtask_id: string;
  task: string;
  related_path?: string | null;
  status: OrchestrationSubtaskStatus;
  worker_id?: string | null;
  tier?: WorkerTier | null;
  job_id?: string | null;
  race_id?: string | null;
  worktree_path?: string | null;
  branch_name?: string | null;
  verified: boolean;
  diff_stat?: DiffStat | null;
  changed_files: string[];
  summary?: string | null;
  error?: string | null;
  attempts: OrchestrationAttempt[];
}

export interface OrchestrationLeverResult {
  lever_id: string;
  passed: boolean;
  skipped: boolean;
  summary: string;
}

export interface OrchestrationRun {
  run_id: string;
  goal: string;
  playbook: string;
  mode: ExecutionMode;
  escalation_policy: EscalationPolicy;
  phase: OrchestrationPhase;
  history: OrchestrationPhaseRecord[];
  subtasks: OrchestrationSubtask[];
  focus_paths: string[];
  verify_cmd?: string | null;
  acceptance_criteria?: string | null;
  requested_by?: string | null;
  branch?: string | null;
  orient_summary?: string | null;
  lever_plan: string[];
  lever_results: OrchestrationLeverResult[];
  adversarial_result?: AdversarialGateResult | null;
  decision_summary?: DecisionSummary | null;
  preflight?: unknown;
  agent_handoff?: string | null;
  warnings: string[];
  lease_ids: string[];
  board_message_id?: number | null;
  error?: string | null;
  approved: boolean;
  created_at: string;
  updated_at: string;
  finished_at?: string | null;
}

export interface OrchestrationSubtaskInput {
  task: string;
  related_path?: string | null;
}

export interface OrchestrationRunRequest {
  goal: string;
  task_type?: string | null;
  mode?: ExecutionMode | null;
  subtasks?: OrchestrationSubtaskInput[];
  focus_paths?: string[];
  verify_cmd?: string | null;
  acceptance_criteria?: string | null;
  wait_for_result?: boolean | null;
}

export type OrchestrationAction = "approve" | "retry" | "escalate" | "cancel";

export interface OrchestrationActionRequest {
  action: OrchestrationAction;
  note?: string | null;
  wait_for_result?: boolean | null;
}

export interface ThrashingTriggerConfig {
  enabled: boolean;
  failure_threshold: number;
  window_min: number;
}

export interface PostMilestoneTriggerConfig {
  enabled: boolean;
  min_diff_lines: number;
  idle_after_sec: number;
}

export interface HygieneAlertTriggerConfig {
  enabled: boolean;
}

export interface WelcomeBackTriggerConfig {
  enabled: boolean;
  away_threshold_hours: number;
}

export interface ProactiveTriggersConfig {
  thrashing: ThrashingTriggerConfig;
  post_milestone: PostMilestoneTriggerConfig;
  hygiene_alert: HygieneAlertTriggerConfig;
  welcome_back: WelcomeBackTriggerConfig;
}

export interface ProactiveConfig {
  enabled: boolean;
  worker_id: string;
  prompt_language: string;
  focus_guard_sec: number;
  max_per_hour: number;
  topic_cooldown_min: number;
  max_prompt_chars: number;
  triggers: ProactiveTriggersConfig;
}

export interface GitConfig {
  auto_branch: boolean;
  branch_prefix: string;
  pr_automerge_label: boolean;
  base_branches: string[];
}

export interface PineburstConfig {
  presets: BurstPreset[];
  lsp: Record<string, LspServerConfig>;
  hooks: HooksConfig;
  worker_pool?: WorkerPoolConfig;
  librarian?: LibrarianConfig;
  research?: ResearchConfig;
  architecture_guard?: ArchitectureGuardConfig;
  gatekeeper?: GatekeeperConfig;
  orchestration?: OrchestrationConfig;
  proactive?: ProactiveConfig;
  git?: GitConfig;
  board?: {
    auto_post_events?: boolean;
  };
  adversarial_gate?: AdversarialGateConfig;
  taste_compiler?: TasteCompilerConfig;
  speculative?: SpeculativeConfig;
  pr_receipt?: PrReceiptConfig;
  cost_router?: CostRouterConfig;
  semantic_graph?: SemanticGraphConfig;
}

export interface PulseRequest {
  agent_id: string;
  agent_name?: string | null;
  cwd?: string | null;
  action: PulseAction;
  path: string;
  start_line: number;
  end_line?: number | null;
}

export interface RunCommandRequest {
  widget_id?: string | null;
  label?: string | null;
  command: string;
  cwd?: string | null;
  inputs?: Record<string, unknown> | null;
  destructive?: boolean | null;
  confirmed?: boolean | null;
}

export interface BoardMessage {
  id: number;
  timestamp: string;
  from_agent: string;
  from_agent_name: string | null;
  from_agent_color: string | null;
  from_agent_avatar: string | null;
  to_agent: string | null;
  content: string;
  related_path: string | null;
  metadata?: Record<string, unknown> | null;
}

export interface BoardPostRequest {
  from_agent?: string | null;
  to_agent?: string | null;
  content: string;
  related_path?: string | null;
}

export type TrajectoryKind = "read" | "edit" | "open";

export interface TrajectoryEvent {
  id: number;
  timestamp: string;
  agent_id: string;
  agent_name: string;
  agent_color: string;
  agent_avatar: string;
  kind: TrajectoryKind;
  path: string;
  start_line: number;
  end_line: number;
  title: string | null;
  symbol_name: string | null;
  worktree_path?: string | null;
  branch_name?: string | null;
}

export interface QaContext {
  path: string;
  start_line: number;
  end_line: number;
  branch?: string | null;
  snippet?: string | null;
}

export type QaStatus = "streaming" | "done" | "failed";

export interface QaEntry {
  id: string;
  created_at: string;
  project_path: string;
  question: string;
  answer: string;
  responder: string;
  responder_name?: string | null;
  responder_avatar?: string | null;
  responder_color?: string | null;
  context?: QaContext | null;
  pinned: boolean;
  status: QaStatus;
  error?: string | null;
}

export interface AskRequest {
  question: string;
  worker_id?: string | null;
  context?: QaContext | null;
  language?: string | null;
}

export interface PinQaRequest {
  pinned: boolean;
}

export interface SwitchWorkspaceRequest {
  workspace_root: string;
}

export interface ProjectEntry {
  id: string;
  name: string;
  root_path: string;
  pinned: boolean;
  hidden: boolean;
  last_active_at: string;
}

export interface ProjectRegistry {
  active_project_id?: string | null;
  projects: ProjectEntry[];
}

export interface ProjectAgentBadge {
  id: string;
  name: string;
  avatar: string;
  color: string;
  status: AgentStatus;
}

export interface ProjectView {
  id: string;
  name: string;
  root_path: string;
  pinned: boolean;
  hidden: boolean;
  last_active_at: string;
  is_active: boolean;
  active_agents: ProjectAgentBadge[];
}

export interface ProjectRegistrySnapshot {
  active_project_id?: string | null;
  projects: ProjectView[];
}

export interface SwitchProjectRequest {
  project_id: string;
}

export interface PinProjectRequest {
  pinned: boolean;
}

export interface HideProjectRequest {
  hidden: boolean;
}

export interface CatalogEntry {
  path: string;
  kind: string;
  hash: string;
  line_count: number;
  headers: string[];
  links: string[];
  symbols: string[];
  arch_status?: string | null;
  updated_at: string;
}

export interface CatalogSnapshot {
  workspace_root: string;
  updated_at: string;
  total_files: number;
  entries: CatalogEntry[];
  top_dirs: string[];
}

export type ResearchStatus = "draft" | "active" | "superseded" | "archived";

export interface ResearchDoc {
  path: string;
  slug: string;
  topic: string;
  status: ResearchStatus;
  researched_at: string;
  expires_after_days: number;
  related_paths: string[];
  related_deps: string[];
  tags: string[];
  decision?: string | null;
  superseded_by?: string | null;
  sources: string[];
  is_stale: boolean;
  stale_reason?: string | null;
  summary?: string | null;
  content: string;
}

export interface BriefPointer {
  path: string;
  start_line: number;
  end_line: number;
  symbol_name?: string | null;
  reason: string;
  arch_status?: string | null;
}

export interface BriefingPackage {
  task: string;
  max_tokens: number;
  pointers: BriefPointer[];
  doc_sections: Record<string, unknown>[];
  research: ResearchDoc[];
  active_context: Record<string, unknown>;
  arch_guard: Record<string, unknown>;
  legacy_warnings: string[];
  canonical_refs: CanonicalRule[];
  excluded_candidates: string[];
  top_dirs: string[];
  orchestration_hint?: string | null;
  semantic_context?: SemanticBriefEntry[];
}

export interface TidyMove {
  from: string;
  to: string;
  reason: string;
  affected_refs: string[];
}

export interface TidyPlan {
  plan_id: string;
  created_at: string;
  moves: TidyMove[];
  estimated_blast_radius: number;
  status: string;
}

export interface AuditReport {
  target: string;
  broken_links: Record<string, unknown>[];
  stale_research: ResearchDoc[];
  debt_hotspots: Record<string, unknown>[];
  tidy_plan?: TidyPlan | null;
  summary: string;
}

export interface ArchGuardViolation {
  rule: string;
  path: string;
  detail: string;
  prefer_instead?: string | null;
}

export interface ArchGuardReport {
  passed: boolean;
  violations: ArchGuardViolation[];
  summary: string;
}

export type LeaseMode = "read" | "write" | "exclusive";

export interface ResourceLease {
  lease_id: string;
  resource: string;
  agent_id: string;
  agent_name: string;
  agent_avatar: string;
  agent_color: string;
  mode: LeaseMode;
  acquired_at: string;
  expires_at: string;
  reason?: string | null;
}

export type ClaimStatus = "granted" | "denied";

export interface ClaimRequest {
  agent_id?: string | null;
  resource: string;
  mode: LeaseMode;
  ttl_sec?: number | null;
  reason?: string | null;
}

export interface ClaimResponse {
  status: ClaimStatus;
  lease?: ResourceLease | null;
  held_by?: string | null;
  expires_in_sec?: number | null;
  reason?: string | null;
}

export type ProactiveTriggerId =
  | "thrashing"
  | "post_milestone"
  | "hygiene_alert"
  | "welcome_back";

export interface ProactivePromptRecord {
  id: string;
  trigger_id: ProactiveTriggerId;
  headline: string;
  prompt_text: string;
  related_paths: string[];
  created_at: string;
}

export interface ProactiveStatus {
  enabled: boolean;
  snoozed_until?: string | null;
  muted_triggers: ProactiveTriggerId[];
  hourly_count: number;
  max_per_hour: number;
  recent_prompts: ProactivePromptRecord[];
}

export interface CreateReviewRequest {
  path: string;
  start_line: number;
  end_line: number;
  snippet?: string | null;
  comment: string;
  branch_name?: string | null;
  worktree_path?: string | null;
  job_id?: string | null;
}

export interface ReviewItem extends CreateReviewRequest {
  id: string;
  status: "open" | "resolved";
  created_at: string;
  resolved_at?: string | null;
  resolved_by?: string | null;
  resolution_note?: string | null;
}

export interface ReviewQuery {
  status?: "open" | "all";
  path?: string;
  job_id?: string;
}

export interface ResolveReviewRequest {
  resolved_by?: string;
  resolution_note?: string;
}

export interface HubStateSnapshot {
  workspace_root: string;
  hub_port: number;
  agents: AgentSession[];
  history: CodeLocation[];
  active_location: CodeLocation | null;
  pulses: PulseCursor[];
  notes: Record<string, InlineNote[]>;
  diffs: Record<string, LineDiff[]>;
  worktree_diffs?: Record<string, Record<string, LineDiff[]>>;
  active_branch: BranchGraph | null;
  widgets: BurstWidget[];
  streams: StreamRun[];
  board?: BoardMessage[];
  reviews?: ReviewItem[];
  trajectory?: TrajectoryEvent[];
  worker_pool?: WorkerPoolSnapshot;
  qa_history?: QaEntry[];
  leases?: ResourceLease[];
  proactive_status?: ProactiveStatus | null;
  active_playbook?: string | null;
  project_registry?: ProjectRegistrySnapshot;
  races?: RaceSession[];
  orchestration_runs?: OrchestrationRun[];
  taste_rules?: TasteRule[];
  speculative_inbox?: SpeculativeItem[];
  cost_savings?: CostSavingsReport;
  config: PineburstConfig;
}

export type HubEvent =
  | { type: "agent_updated"; payload: AgentSession }
  | {
      type: "location_opened";
      payload: { location: CodeLocation; focus: boolean };
    }
  | { type: "pulse_updated"; payload: PulseCursor }
  | {
      type: "file_diff_updated";
      payload: { path: string; diffs: LineDiff[] };
    }
  | {
      type: "worktree_diff_updated";
      payload: { worktree_path: string; path: string; diffs: LineDiff[] };
    }
  | { type: "branch_updated"; payload: BranchGraph }
  | { type: "semantic_graph_updated"; payload: SemanticGraphProgress }
  | { type: "burst_updated"; payload: BurstWidget }
  | { type: "burst_removed"; payload: { widget_id: string } }
  | { type: "stream_started"; payload: StreamRun }
  | { type: "stream_chunk"; payload: StreamChunk }
  | {
      type: "stream_finished";
      payload: {
        run_id: string;
        status: StreamStatus;
        exit_code: number | null;
        finished_at: string;
      };
    }
  | { type: "board_posted" | "board_message_updated"; payload: BoardMessage }
  | { type: "reviews_updated"; payload: ReviewItem[] }
  | { type: "trajectory_recorded"; payload: TrajectoryEvent }
  | { type: "config_updated"; payload: PineburstConfig }
  | { type: "worker_pool_updated"; payload: WorkerPoolSnapshot }
  | {
      type: "worktree_updated";
      payload: { worktree_path: string; status: WorktreeLandStatus; job_id: string | null };
    }
  | { type: "worker_job_updated"; payload: WorkerJob }
  | { type: "ask_started"; payload: QaEntry }
  | { type: "ask_chunk"; payload: { id: string; chunk: string } }
  | { type: "ask_finished"; payload: QaEntry }
  | { type: "ask_deleted"; payload: { id: string } }
  | { type: "workspace_changed"; payload: { workspace_root: string } }
  | { type: "leases_updated"; payload: ResourceLease[] }
  | { type: "proactive_status_updated"; payload: ProactiveStatus }
  | { type: "catalog_updated"; payload: CatalogSnapshot }
  | { type: "project_registry_updated"; payload: ProjectRegistrySnapshot }
  | { type: "race_updated"; payload: RaceSession }
  | { type: "taste_rules_updated"; payload: TasteRule[] }
  | { type: "speculative_inbox_updated"; payload: SpeculativeItem[] }
  | { type: "cost_savings_updated"; payload: CostSavingsReport }
  | { type: "orchestration_updated"; payload: OrchestrationRun };

export type UpdatePhase =
  | "idle"
  | "checking"
  | "available"
  | "up_to_date"
  | "downloading"
  | "ready"
  | "error";

export interface UpdateStatusPayload {
  current_version: string;
  default_endpoint: string;
  status: UpdatePhase;
  available_version?: string | null;
  body?: string | null;
  date?: string | null;
  downloaded_bytes: number;
  total_bytes?: number | null;
  error?: string | null;
}

export interface DetectedCliAgent {
  id: string;
  display_name: string;
  command: string;
  path: string;
}

export interface DetectedLocalServer {
  id: string;
  display_name: string;
  endpoint: string;
  models: string[];
}

export interface SuggestedVerifyCmd {
  command: string;
  reason: string;
}

export interface CliInstallStatus {
  installed: boolean;
  symlink_path: string;
  target_path: string | null;
  in_path: boolean;
  shell_hint: string | null;
}

export interface EnvironmentDetectResult {
  workspace_root: string;
  is_standby_workspace: boolean;
  has_config_file: boolean;
  cli_agents: DetectedCliAgent[];
  local_servers: DetectedLocalServer[];
  suggested_verify_cmd: SuggestedVerifyCmd | null;
  cli_status: CliInstallStatus;
}

// ============================================================================
// Pineburst v2.0 (Project Seatbelt) Types
// ============================================================================

export interface AdversarialGateConfig {
  enabled: boolean;
  require_different_model_family: boolean;
  breaker_worker_id: string;
  max_adversarial_rounds: number;
  min_diff_lines_to_trigger: number;
}

export interface TasteCompilerConfig {
  enabled: boolean;
  auto_extract_from_reviews: boolean;
  require_approval_for_new_rules: boolean;
  share_in_repo_path: string;
}

export interface SpeculativeConfig {
  enabled: boolean;
  allowed_tiers: WorkerTier[];
  daily_budget_usd: number;
  triggers: string[];
}

export interface PrReceiptConfig {
  enabled: boolean;
  include_breaker_summary: boolean;
  include_blast_radius: boolean;
}

export interface CostRouterConfig {
  auto_downgrade_retries_to_fast: boolean;
  track_estimated_savings: boolean;
}

export type DecisionSeverity = "high" | "medium" | "low";

export interface KeyDecision {
  id: string;
  title: string;
  category: string;
  impact: string;
  severity: DecisionSeverity;
  path?: string | null;
  detail?: string | null;
  irreversible: boolean;
}

export type ProofArtifactKind =
  | "test_run"
  | "command_output"
  | "diff_snapshot"
  | "adversarial_gate"
  | "architecture_guard"
  | "ui_snapshot";

export interface BehaviorProof {
  kind: ProofArtifactKind;
  title: string;
  passed: boolean;
  command?: string | null;
  summary: string;
  duration_ms?: number | null;
  exit_code?: number | null;
  before_snapshot?: string | null;
  after_snapshot?: string | null;
  metrics: Record<string, string>;
}

export interface AdversarialFinding {
  title: string;
  severity: DecisionSeverity;
  category: string;
  detail: string;
  path?: string | null;
  repro_test?: string | null;
}

export interface AdversarialGateResult {
  status: string;
  builder_worker_id: string;
  builder_family: string;
  breaker_worker_id?: string | null;
  breaker_family?: string | null;
  rounds_executed: number;
  survived: boolean;
  survival_score: number;
  findings: AdversarialFinding[];
  summary: string;
  evaluated_at: string;
}

export interface DecisionSummary {
  job_id?: string | null;
  worker_id?: string | null;
  worktree_path?: string | null;
  branch_name?: string | null;
  headline: string;
  top_decisions: KeyDecision[];
  proofs: BehaviorProof[];
  diff_stat: DiffStat;
  changed_files: string[];
  verified: boolean;
  battle_tested: boolean;
  adversarial_result?: AdversarialGateResult | null;
  arch_guard_violations: number;
  generated_at: string;
}

export interface DecisionCardRequest {
  worktree_path?: string | null;
  job_id?: string | null;
  worker_id?: string | null;
}

export interface AdversarialVerifyRequest {
  worktree_path: string;
  builder_worker_id?: string | null;
  breaker_worker_id?: string | null;
  job_id?: string | null;
  max_rounds?: number | null;
  force?: boolean | null;
}

export type RaceSessionStatus =
  | "running"
  | "completed"
  | "winner_selected"
  | "failed";

export interface RaceCandidateScore {
  worker_id: string;
  worker_name: string;
  model_family: string;
  tier: WorkerTier;
  job_id?: string | null;
  worktree_path?: string | null;
  branch_name?: string | null;
  status: string;
  verified: boolean;
  battle_tested: boolean;
  breaker_survival_score: number;
  diff_stat: DiffStat;
  arch_guard_violations: number;
  duration_ms: number;
  estimated_cost_usd: number;
  composite_score: number;
  summary?: string | null;
  error?: string | null;
  decision_summary?: DecisionSummary | null;
}

export interface RaceSession {
  race_id: string;
  goal: string;
  related_path?: string | null;
  status: RaceSessionStatus;
  started_at: string;
  finished_at?: string | null;
  winner_worker_id?: string | null;
  candidates: RaceCandidateScore[];
}

export interface RaceDispatchRequest {
  goal: string;
  worker_ids?: string[];
  related_path?: string | null;
  verify_cmd?: string | null;
  run_adversarial?: boolean | null;
  wait_for_result?: boolean | null;
  force_worktree?: boolean | null;
}

export interface RaceSelectWinnerRequest {
  worker_id: string;
  reason?: string | null;
  cleanup_losers?: boolean | null;
  land_winner?: boolean | null;
  land_mode?: WorktreeLandMode | null;
  commit_message?: string | null;
}

export type TasteSignalKind =
  | "review_comment"
  | "direct_edit_diff"
  | "race_selection"
  | "worktree_rejected"
  | "destructive_denied";

export interface TasteSignal {
  id: string;
  kind: TasteSignalKind;
  summary: string;
  path?: string | null;
  snippet?: string | null;
  tags: string[];
  created_at: string;
}

export type TasteRuleScope = "repo" | "global";
export type TasteRuleStatus = "pending" | "approved" | "dismissed";

export interface TasteRule {
  id: string;
  title: string;
  instruction: string;
  rationale: string;
  scope: TasteRuleScope;
  status: TasteRuleStatus;
  confidence: number;
  evidence_count: number;
  source_signals: string[];
  do_not_mimic_pattern?: string | null;
  prefer_instead?: string | null;
  created_at: string;
  updated_at: string;
}

export interface TasteCompileReport {
  signals_analyzed: number;
  newly_proposed: TasteRule[];
  all_rules: TasteRule[];
  draft_markdown_path: string;
  repo_yaml_path: string;
  global_yaml_path?: string | null;
}

export interface TasteRuleDecisionRequest {
  approve: boolean;
  scope?: TasteRuleScope | null;
  add_to_arch_guard?: boolean | null;
}

export interface RecordTasteSignalRequest {
  kind: TasteSignalKind;
  summary: string;
  path?: string | null;
  snippet?: string | null;
  tags?: string[];
}

export type SpeculativeTriggerKind =
  | "test_failure"
  | "todo_pine"
  | "assigned_issue"
  | "thrashing";

export type SpeculativeStatus = "running" | "ready" | "landed" | "discarded";

export interface SpeculativeItem {
  id: string;
  trigger: SpeculativeTriggerKind;
  title: string;
  summary: string;
  source_ref?: string | null;
  worktree_path: string;
  branch_name?: string | null;
  worker_id: string;
  job_id?: string | null;
  status: SpeculativeStatus;
  verified: boolean;
  battle_tested: boolean;
  estimated_cost_usd: number;
  decision_summary?: DecisionSummary | null;
  created_at: string;
  updated_at: string;
}

export interface TriggerSpeculativeRequest {
  trigger: SpeculativeTriggerKind;
  title: string;
  task: string;
  source_ref?: string | null;
  related_path?: string | null;
  verify_cmd?: string | null;
}

export interface CostSavingsReport {
  total_routed_tasks: number;
  fast_downgraded_retries: number;
  estimated_saved_usd: number;
  estimated_saved_hours: number;
  daily_speculative_spent_usd: number;
  daily_speculative_budget_usd: number;
  remaining_speculative_budget_usd: number;
  updated_at: string;
}

// ============================================================================
// Semantic Tree Graph (L1–L3 natural-language layer over the Branch L0 graph)
// ============================================================================

export type SemanticLevel = "l1" | "l2" | "l3";

export interface SymbolEvidence {
  symbol_id: string;
  symbol_name: string;
  path: string;
  start_line: number;
  end_line: number;
}

export interface SemanticNode {
  id: string;
  level: SemanticLevel;
  label: string;
  summary: string;
  parent_id?: string | null;
  children_ids: string[];
  evidence: SymbolEvidence[];
  collapsed_utils: string[];
  content_hash: string;
  is_stale: boolean;
  shared_callers_count: number;
  /** "heuristic" | "worker:<id>" | "external" */
  label_source: string;
}

export interface SemanticEdge {
  id: string;
  level: SemanticLevel;
  source: string;
  target: string;
  label?: string | null;
  weight: number;
  underlying_edges: string[];
}

export interface SemanticUtility {
  evidence: SymbolEvidence;
  fan_in: number;
}

export interface SemanticGraph {
  version: number;
  scope: string;
  generated_at: string;
  summarizer: string;
  nodes: SemanticNode[];
  edges: SemanticEdge[];
  utilities: SemanticUtility[];
  files_scanned: number;
  truncated: boolean;
}

export interface SemanticGraphProgress {
  scope: string;
  phase: "static" | "summarizing" | "done" | "stale" | "error" | string;
  done: number;
  total: number;
  message?: string | null;
  graph?: SemanticGraph | null;
}

export interface SemanticBriefEntry {
  node_id: string;
  level: SemanticLevel;
  label: string;
  summary: string;
  evidence: string[];
  is_stale: boolean;
}

export interface SemanticGraphConfig {
  enabled: boolean;
  worker_id?: string | null;
  tier_routing: "single" | "tiered";
  l2_worker_id?: string | null;
  language: string;
  max_depth: number;
  max_l1_lines: number;
  utility_fan_in_threshold: number;
  auto_refresh_on_save: boolean;
  include_in_brief: boolean;
}

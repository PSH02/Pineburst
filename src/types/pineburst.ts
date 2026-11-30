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

export interface PlaybookConfig {
  preferred_impl_tier?: WorkerTier | null;
  preferred_review_worker?: string | null;
  require_doc_sync?: boolean | null;
  prefer_minimal_diff?: boolean | null;
}

export interface OrchestrationConfig {
  enabled: boolean;
  auto_inject_hint_in_brief: boolean;
  default_escalation_policy: string;
  external_skill_path?: string | null;
  custom_rules: string[];
  playbooks: Record<string, PlaybookConfig>;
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
  | { type: "project_registry_updated"; payload: ProjectRegistrySnapshot };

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

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AdversarialGateResult,
  AdversarialVerifyRequest,
  AskRequest,
  BoardMessage,
  BoardPostRequest,
  BranchGraph,
  SemanticGraph,
  SemanticLevel,
  BriefingPackage,
  BurstWidget,
  CatalogSnapshot,
  CliInstallStatus,
  CodeLocation,
  CostSavingsReport,
  CreateReviewRequest,
  DecisionCardRequest,
  DecisionSummary,
  ReviewItem,
  ReviewQuery,
  ResolveReviewRequest,
  DispatchWorkerRequest,
  DispatchWorkerResponse,
  EnvironmentDetectResult,
  FilePayload,
  HubEvent,
  HubStateSnapshot,
  PineburstConfig,
  ProactiveStatus,
  ProactiveTriggerId,
  ProjectRegistrySnapshot,
  QaEntry,
  RaceDispatchRequest,
  RaceSelectWinnerRequest,
  RaceSession,
  RecordTasteSignalRequest,
  RerunVerifyRequest,
  ResearchDoc,
  ResourceLease,
  RunCommandRequest,
  RunLeverRequest,
  RunLeverResponse,
  SpeculativeItem,
  StreamRun,
  TasteCompileReport,
  TasteRule,
  TasteRuleDecisionRequest,
  TasteSignal,
  TidyPlan,
  ToggleWorkerRequest,
  TrajectoryEvent,
  TriggerSpeculativeRequest,
  UpdateStatusPayload,
  WorkerConfig,
  WorkerJob,
  WorkerPoolSnapshot,
  WorkerTestResult,
  WorkerView,
  WorktreeAvailability,
  WorktreeDiscardRequest,
  WorktreeLandRequest,
  WorktreeLandResponse,
  WorktreeLandStatus,
  WorktreePreflightRequest,
  WorktreePreflightResponse,
  OrchestrationActionRequest,
  OrchestrationRun,
  OrchestrationRunRequest,
} from "../types/pineburst";

const DEFAULT_HUB_PORT = "47831";

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function getHubPort(): string {
  if (typeof window !== "undefined") {
    const queryPort = new URLSearchParams(window.location.search).get(
      "hubPort",
    );
    if (queryPort && /^\d+$/.test(queryPort)) {
      return queryPort;
    }
  }
  const envPort = import.meta.env.VITE_PINEBURST_PORT as string | undefined;
  if (envPort && /^\d+$/.test(envPort)) {
    return envPort;
  }
  return DEFAULT_HUB_PORT;
}

export function getHubBaseUrl(): string {
  return `http://127.0.0.1:${getHubPort()}`;
}

async function httpRequest<T>(
  path: string,
  init?: RequestInit,
): Promise<T> {
  const res = await fetch(`${getHubBaseUrl()}${path}`, {
    ...init,
    headers: {
      "Content-Type": "application/json",
      ...(init?.headers ?? {}),
    },
  });
  if (!res.ok) {
    const text = await res.text().catch(() => res.statusText);
    throw new Error(`HTTP ${res.status}: ${text}`);
  }
  if (res.status === 204) {
    return undefined as T;
  }
  return (await res.json()) as T;
}

export async function getSnapshot(): Promise<HubStateSnapshot> {
  if (isTauri()) {
    return invoke<HubStateSnapshot>("get_snapshot");
  }
  return httpRequest<HubStateSnapshot>("/api/snapshot");
}

export function listReviews(query: ReviewQuery = {}): Promise<ReviewItem[]> {
  if (isTauri()) return invoke("list_reviews", { query });
  const params = new URLSearchParams();
  if (query.status) params.set("status", query.status);
  if (query.path) params.set("path", query.path);
  if (query.job_id) params.set("job_id", query.job_id);
  return httpRequest(`/api/reviews?${params}`);
}

export function createReview(request: CreateReviewRequest): Promise<ReviewItem> {
  if (isTauri()) return invoke("create_review", { request });
  return httpRequest("/api/reviews", { method: "POST", body: JSON.stringify(request) });
}

export function resolveReview(id: string, request: ResolveReviewRequest = {}): Promise<ReviewItem> {
  if (isTauri()) return invoke("resolve_review", { id, request });
  return httpRequest(`/api/reviews/${encodeURIComponent(id)}/resolve`, {
    method: "POST", body: JSON.stringify(request),
  });
}

export function deleteReview(id: string): Promise<boolean> {
  if (isTauri()) return invoke("delete_review", { id });
  return httpRequest(`/api/reviews/${encodeURIComponent(id)}`, { method: "DELETE" });
}

export async function getFile(
  path: string,
  agentId?: string,
  worktreePath?: string,
): Promise<FilePayload> {
  if (isTauri()) {
    return invoke<FilePayload>("read_file_payload", {
      path,
      agentId: agentId ?? null,
      worktreePath: worktreePath ?? null,
    });
  }
  const params = new URLSearchParams({ path });
  if (agentId) {
    params.set("agent_id", agentId);
  }
  if (worktreePath) {
    params.set("worktree_path", worktreePath);
  }
  return httpRequest<FilePayload>(`/api/file?${params.toString()}`);
}

export async function getBoardMessages(params?: {
  since_id?: number;
  mention_only?: boolean;
  agent_id?: string;
}): Promise<BoardMessage[]> {
  if (isTauri()) {
    return invoke<BoardMessage[]>("get_board_messages", {
      sinceId: params?.since_id ?? null,
      mentionOnly: params?.mention_only ?? null,
      agentId: params?.agent_id ?? null,
    });
  }
  const search = new URLSearchParams();
  if (params?.since_id !== undefined) {
    search.set("since_id", String(params.since_id));
  }
  if (params?.mention_only !== undefined) {
    search.set("mention_only", String(params.mention_only));
  }
  if (params?.agent_id) {
    search.set("agent_id", params.agent_id);
  }
  const qs = search.toString();
  return httpRequest<BoardMessage[]>(qs ? `/api/board?${qs}` : "/api/board");
}

export async function postBoardMessage(
  req: BoardPostRequest,
): Promise<BoardMessage> {
  if (isTauri()) {
    return invoke<BoardMessage>("post_board_message", { req });
  }
  return httpRequest<BoardMessage>("/api/board", {
    method: "POST",
    body: JSON.stringify(req),
  });
}

export async function getTrajectory(
  agentId?: string,
): Promise<TrajectoryEvent[]> {
  if (isTauri()) {
    return invoke<TrajectoryEvent[]>("get_trajectory", {
      agentId: agentId ?? null,
    });
  }
  const qs = agentId ? `?agent_id=${encodeURIComponent(agentId)}` : "";
  return httpRequest<TrajectoryEvent[]>(`/api/trajectory${qs}`);
}

export async function openLocation(params: {
  path: string;
  start_line: number;
  end_line: number;
  title?: string;
  note?: string;
  focus?: boolean;
  agent_id?: string;
}): Promise<CodeLocation> {
  if (isTauri()) {
    return invoke<CodeLocation>("open_location", params);
  }
  return httpRequest<CodeLocation>("/api/open", {
    method: "POST",
    body: JSON.stringify(params),
  });
}

export async function queryBranch(params: {
  path: string;
  symbol_name: string;
  depth?: number;
  includeDocs?: boolean;
}): Promise<BranchGraph> {
  if (isTauri()) {
    return invoke<BranchGraph>("query_branch", {
      path: params.path,
      symbol_name: params.symbol_name,
      depth: params.depth,
      includeDocs: params.includeDocs ?? null,
    });
  }
  return httpRequest<BranchGraph>("/api/branch", {
    method: "POST",
    body: JSON.stringify({
      path: params.path,
      symbol_name: params.symbol_name,
      depth: params.depth,
      ...(params.includeDocs !== undefined
        ? { include_docs: params.includeDocs }
        : {}),
    }),
  });
}

export async function runBurstCommand(
  req: RunCommandRequest,
): Promise<StreamRun> {
  if (isTauri()) {
    return invoke<StreamRun>("run_burst_command", { req });
  }
  return httpRequest<StreamRun>("/api/run", {
    method: "POST",
    body: JSON.stringify(req),
  });
}

export async function runLever(
  req: RunLeverRequest,
): Promise<RunLeverResponse> {
  if (isTauri()) {
    return invoke<RunLeverResponse>("run_lever", { req });
  }
  return httpRequest<RunLeverResponse>("/api/levers/run", {
    method: "POST",
    body: JSON.stringify(req),
  });
}

export async function cancelStream(runId: string): Promise<void> {
  if (isTauri()) {
    await invoke<void>("cancel_stream", { runId });
    return;
  }
  await httpRequest<void>(`/api/stream/${encodeURIComponent(runId)}/cancel`, {
    method: "POST",
  });
}

export async function clearBurst(widgetId: string): Promise<void> {
  if (isTauri()) {
    await invoke<void>("clear_burst_widget", { widgetId });
    return;
  }
  await httpRequest<void>(`/api/burst/${encodeURIComponent(widgetId)}`, {
    method: "DELETE",
  });
}

export async function saveBurstPreset(
  widget: BurstWidget,
  name?: string,
): Promise<PineburstConfig> {
  if (isTauri()) {
    return invoke<PineburstConfig>("save_burst_preset", { widget, name });
  }
  return httpRequest<PineburstConfig>("/api/presets", {
    method: "POST",
    body: JSON.stringify({ widget, name }),
  });
}

export async function applyBurstPreset(presetId: string): Promise<BurstWidget> {
  if (isTauri()) {
    return invoke<BurstWidget>("apply_burst_preset", { presetId });
  }
  return httpRequest<BurstWidget>(
    `/api/presets/${encodeURIComponent(presetId)}/apply`,
    { method: "POST" },
  );
}

export async function deleteBurstPreset(
  presetId: string,
): Promise<PineburstConfig> {
  if (isTauri()) {
    return invoke<PineburstConfig>("delete_burst_preset", { presetId });
  }
  return httpRequest<PineburstConfig>(
    `/api/presets/${encodeURIComponent(presetId)}`,
    { method: "DELETE" },
  );
}

export async function updateConfig(
  config: PineburstConfig,
): Promise<PineburstConfig> {
  if (isTauri()) {
    return invoke<PineburstConfig>("update_config", { config });
  }
  return httpRequest<PineburstConfig>("/api/config", {
    method: "PUT",
    body: JSON.stringify(config),
  });
}

export async function listWorkers(
  includeDisabled?: boolean,
): Promise<WorkerPoolSnapshot> {
  if (isTauri()) {
    return invoke<WorkerPoolSnapshot>("list_workers", {
      includeDisabled: includeDisabled ?? null,
    });
  }
  const qs =
    includeDisabled !== undefined
      ? `?include_disabled=${String(includeDisabled)}`
      : "";
  return httpRequest<WorkerPoolSnapshot>(`/api/workers${qs}`);
}

export async function registerWorker(
  config: WorkerConfig,
): Promise<WorkerView> {
  if (isTauri()) {
    return invoke<WorkerView>("register_worker", { config });
  }
  return httpRequest<WorkerView>("/api/workers", {
    method: "POST",
    body: JSON.stringify(config),
  });
}

export async function removeWorker(id: string): Promise<boolean> {
  if (isTauri()) {
    return invoke<boolean>("remove_worker", { id });
  }
  return httpRequest<boolean>(`/api/workers/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}

export async function toggleWorker(
  req: ToggleWorkerRequest,
): Promise<WorkerPoolSnapshot> {
  if (isTauri()) {
    return invoke<WorkerPoolSnapshot>("toggle_worker", {
      id: req.id ?? null,
      enabled: req.enabled,
    });
  }
  return httpRequest<WorkerPoolSnapshot>("/api/workers/toggle", {
    method: "POST",
    body: JSON.stringify(req),
  });
}

export async function resetWorker(id: string): Promise<WorkerView> {
  if (isTauri()) {
    return invoke<WorkerView>("reset_worker", { id });
  }
  return httpRequest<WorkerView>(
    `/api/workers/${encodeURIComponent(id)}/reset`,
    { method: "POST" },
  );
}

export async function testWorker(id: string): Promise<WorkerTestResult> {
  if (isTauri()) {
    return invoke<WorkerTestResult>("test_worker", { id });
  }
  return httpRequest<WorkerTestResult>(
    `/api/workers/${encodeURIComponent(id)}/test`,
    { method: "POST" },
  );
}

export async function dispatchWorker(
  req: DispatchWorkerRequest,
): Promise<DispatchWorkerResponse> {
  if (isTauri()) {
    return invoke<DispatchWorkerResponse>("dispatch_worker", { req });
  }
  return httpRequest<DispatchWorkerResponse>("/api/workers/dispatch", {
    method: "POST",
    body: JSON.stringify(req),
  });
}

export async function rerunWorkerVerify(
  id: string,
  req?: RerunVerifyRequest,
): Promise<WorkerJob> {
  if (isTauri()) {
    return invoke<WorkerJob>("rerun_worker_verify", {
      id,
      req: req ?? null,
    });
  }
  return httpRequest<WorkerJob>(
    `/api/workers/${encodeURIComponent(id)}/verify`,
    {
      method: "POST",
      body: JSON.stringify(req ?? {}),
    },
  );
}

export async function getWorkerJob(jobId: string): Promise<WorkerJob> {
  if (isTauri()) {
    return invoke<WorkerJob>("get_worker_job", { jobId });
  }
  return httpRequest<WorkerJob>(
    `/api/workers/jobs/${encodeURIComponent(jobId)}`,
  );
}

export async function listQaHistory(query?: string): Promise<QaEntry[]> {
  if (isTauri()) {
    return invoke<QaEntry[]>("list_qa_history", { query: query ?? null });
  }
  const qs = query?.trim()
    ? `?q=${encodeURIComponent(query.trim())}`
    : "";
  return httpRequest<QaEntry[]>(`/api/ask/history${qs}`);
}

export async function askQuestion(req: AskRequest): Promise<QaEntry> {
  if (isTauri()) {
    return invoke<QaEntry>("ask_question", { req });
  }
  return httpRequest<QaEntry>("/api/ask", {
    method: "POST",
    body: JSON.stringify(req),
  });
}

export async function pinQaEntry(
  id: string,
  pinned: boolean,
): Promise<QaEntry> {
  if (isTauri()) {
    return invoke<QaEntry>("pin_qa_entry", { id, pinned });
  }
  return httpRequest<QaEntry>(`/api/ask/${encodeURIComponent(id)}/pin`, {
    method: "POST",
    body: JSON.stringify({ pinned }),
  });
}

export async function deleteQaEntry(id: string): Promise<boolean> {
  if (isTauri()) {
    return invoke<boolean>("delete_qa_entry", { id });
  }
  return httpRequest<boolean>(`/api/ask/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}

export async function switchWorkspace(
  workspaceRoot: string,
): Promise<HubStateSnapshot> {
  if (isTauri()) {
    return invoke<HubStateSnapshot>("switch_workspace", { workspaceRoot });
  }
  return httpRequest<HubStateSnapshot>("/api/workspace/switch", {
    method: "POST",
    body: JSON.stringify({ workspace_root: workspaceRoot }),
  });
}

export async function listProjects(): Promise<ProjectRegistrySnapshot> {
  if (isTauri()) {
    return invoke<ProjectRegistrySnapshot>("list_projects");
  }
  return httpRequest<ProjectRegistrySnapshot>("/api/projects");
}

export async function switchProject(
  projectId: string,
): Promise<HubStateSnapshot> {
  if (isTauri()) {
    return invoke<HubStateSnapshot>("switch_project", { projectId });
  }
  return httpRequest<HubStateSnapshot>("/api/projects/switch", {
    method: "POST",
    body: JSON.stringify({ project_id: projectId }),
  });
}

export async function pinProject(
  id: string,
  pinned: boolean,
): Promise<ProjectRegistrySnapshot> {
  if (isTauri()) {
    return invoke<ProjectRegistrySnapshot>("pin_project", { id, pinned });
  }
  return httpRequest<ProjectRegistrySnapshot>(
    `/api/projects/${encodeURIComponent(id)}/pin`,
    {
      method: "POST",
      body: JSON.stringify({ pinned }),
    },
  );
}

export async function hideProject(
  id: string,
  hidden: boolean,
): Promise<ProjectRegistrySnapshot> {
  if (isTauri()) {
    return invoke<ProjectRegistrySnapshot>("hide_project", { id, hidden });
  }
  return httpRequest<ProjectRegistrySnapshot>(
    `/api/projects/${encodeURIComponent(id)}/hide`,
    {
      method: "POST",
      body: JSON.stringify({ hidden }),
    },
  );
}

export async function getCatalog(refresh?: boolean): Promise<CatalogSnapshot> {
  if (isTauri()) {
    return invoke<CatalogSnapshot>("get_catalog", {
      refresh: refresh ?? null,
    });
  }
  const qs = refresh !== undefined ? `?refresh=${String(refresh)}` : "";
  return httpRequest<CatalogSnapshot>(`/api/catalog${qs}`);
}

export async function getBriefing(params: {
  task: string;
  maxTokens?: number;
  relatedPaths?: string[];
}): Promise<BriefingPackage> {
  if (isTauri()) {
    return invoke<BriefingPackage>("get_briefing", {
      task: params.task,
      maxTokens: params.maxTokens ?? null,
      relatedPaths: params.relatedPaths ?? null,
    });
  }
  return httpRequest<BriefingPackage>("/api/briefing", {
    method: "POST",
    body: JSON.stringify({
      task: params.task,
      max_tokens: params.maxTokens,
      related_paths: params.relatedPaths,
    }),
  });
}

export async function listResearch(
  includeStaleOnly?: boolean,
): Promise<ResearchDoc[]> {
  if (isTauri()) {
    return invoke<ResearchDoc[]>("list_research", {
      includeStaleOnly: includeStaleOnly ?? null,
    });
  }
  const qs =
    includeStaleOnly !== undefined
      ? `?stale_only=${String(includeStaleOnly)}`
      : "";
  return httpRequest<ResearchDoc[]>(`/api/research${qs}`);
}

export async function listLeases(): Promise<ResourceLease[]> {
  if (isTauri()) {
    return invoke<ResourceLease[]>("list_leases");
  }
  return httpRequest<ResourceLease[]>("/api/leases");
}

export async function releaseLease(leaseId: string): Promise<boolean> {
  if (isTauri()) {
    return invoke<boolean>("release_lease", { leaseId });
  }
  return httpRequest<boolean>(`/api/leases/${encodeURIComponent(leaseId)}`, {
    method: "DELETE",
  });
}

export async function approveTidyPlan(
  planId: string,
  approved: boolean,
): Promise<TidyPlan> {
  if (isTauri()) {
    return invoke<TidyPlan>("approve_tidy_plan", { planId, approved });
  }
  return httpRequest<TidyPlan>(
    `/api/tidy/${encodeURIComponent(planId)}/approve`,
    {
      method: "POST",
      body: JSON.stringify({ approved }),
    },
  );
}

export async function getProactiveStatus(): Promise<ProactiveStatus> {
  if (isTauri()) {
    return invoke<ProactiveStatus>("get_proactive_status");
  }
  return httpRequest<ProactiveStatus>("/api/proactive/status");
}

export async function toggleProactive(
  enabled: boolean,
): Promise<ProactiveStatus> {
  if (isTauri()) {
    return invoke<ProactiveStatus>("toggle_proactive", { enabled });
  }
  return httpRequest<ProactiveStatus>("/api/proactive/toggle", {
    method: "POST",
    body: JSON.stringify({ enabled }),
  });
}

export async function snoozeProactive(
  minutes: number,
): Promise<ProactiveStatus> {
  if (isTauri()) {
    return invoke<ProactiveStatus>("snooze_proactive", { minutes });
  }
  return httpRequest<ProactiveStatus>("/api/proactive/snooze", {
    method: "POST",
    body: JSON.stringify({ minutes }),
  });
}

export async function muteProactiveTrigger(
  triggerId: ProactiveTriggerId,
  muted: boolean,
): Promise<ProactiveStatus> {
  if (isTauri()) {
    return invoke<ProactiveStatus>("mute_proactive_trigger", {
      triggerId,
      muted,
    });
  }
  return httpRequest<ProactiveStatus>("/api/proactive/mute", {
    method: "POST",
    body: JSON.stringify({ trigger_id: triggerId, muted }),
  });
}

export async function getOrchestrationSkill(): Promise<{
  content: string;
  source: string;
  playbook?: string | null;
}> {
  if (isTauri()) {
    return invoke<{
      content: string;
      source: string;
      playbook?: string | null;
    }>("get_orchestration_skill");
  }
  return httpRequest<{
    content: string;
    source: string;
    playbook?: string | null;
  }>("/api/orchestration/skill");
}

function worktreeRequest<T>(
  command: string,
  route: string,
  req: WorktreePreflightRequest,
): Promise<T> {
  return isTauri()
    ? invoke<T>(command, { req })
    : httpRequest<T>(`/api/worktrees/${route}`, {
        method: "POST",
        body: JSON.stringify(req),
      });
}

export function getWorktreeAvailability(req: WorktreePreflightRequest) {
  return worktreeRequest<WorktreeAvailability>("worktree_availability", "availability", req);
}

export function preflightWorktree(req: WorktreePreflightRequest) {
  return worktreeRequest<WorktreePreflightResponse>("preflight_worktree", "preflight", req);
}

export function landWorktree(req: WorktreeLandRequest) {
  return worktreeRequest<WorktreeLandResponse>("land_worktree", "land", req);
}

export function discardWorktree(req: WorktreeDiscardRequest) {
  return worktreeRequest<WorktreeLandStatus>("discard_worktree", "discard", req);
}

export function subscribeEvents(onEvent: (event: HubEvent) => void): () => void {
  if (isTauri()) {
    let active = true;
    let unlisten: UnlistenFn | null = null;
    void listen<HubEvent>("pineburst:event", (msg) => {
      if (active) {
        onEvent(msg.payload);
      }
    }).then((fn) => {
      if (!active) {
        fn();
      } else {
        unlisten = fn;
      }
    });
    return () => {
      active = false;
      if (unlisten) {
        unlisten();
      }
    };
  }

  const es = new EventSource(`${getHubBaseUrl()}/api/events`);
  es.onmessage = (msg) => {
    try {
      const parsed = JSON.parse(msg.data) as HubEvent;
      onEvent(parsed);
    } catch {
      // ignore malformed keepalive/event payloads
    }
  };
  return () => {
    es.close();
  };
}

export async function getUpdateStatus(): Promise<UpdateStatusPayload | null> {
  if (!isTauri()) return null;
  return invoke<UpdateStatusPayload>("get_update_status");
}

export async function checkForUpdates(
  endpoint?: string | null,
): Promise<UpdateStatusPayload | null> {
  if (!isTauri()) return null;
  return invoke<UpdateStatusPayload>("check_for_updates", {
    endpoint: endpoint?.trim() ? endpoint.trim() : null,
  });
}

export async function installUpdate(endpoint?: string | null): Promise<void> {
  if (!isTauri()) return;
  await invoke<void>("install_update", {
    endpoint: endpoint?.trim() ? endpoint.trim() : null,
  });
}

export function subscribeUpdateEvents(
  onUpdate: (status: UpdateStatusPayload) => void,
): () => void {
  if (!isTauri()) return () => {};
  let active = true;
  let unlisten: UnlistenFn | null = null;
  void listen<UpdateStatusPayload>("pineburst:update", (msg) => {
    if (active) {
      onUpdate(msg.payload);
    }
  }).then((fn) => {
    if (!active) {
      fn();
    } else {
      unlisten = fn;
    }
  });
  return () => {
    active = false;
    if (unlisten) {
      unlisten();
    }
  };
}

export async function detectEnvironment(): Promise<EnvironmentDetectResult> {
  if (isTauri()) {
    return invoke<EnvironmentDetectResult>("detect_environment");
  }
  return httpRequest<EnvironmentDetectResult>("/api/onboarding/detect");
}

export async function getCliInstallStatus(): Promise<CliInstallStatus> {
  if (isTauri()) {
    return invoke<CliInstallStatus>("get_cli_install_status");
  }
  return httpRequest<CliInstallStatus>("/api/setup/cli-status");
}

export async function installCliSymlink(): Promise<CliInstallStatus> {
  if (isTauri()) {
    return invoke<CliInstallStatus>("install_cli_symlink");
  }
  return httpRequest<CliInstallStatus>("/api/setup/install-cli", {
    method: "POST",
  });
}

// ============================================================================
// Pineburst v2.0 (Project Seatbelt) API Functions
// ============================================================================

export async function getDecisionCard(
  req: DecisionCardRequest,
): Promise<DecisionSummary> {
  if (isTauri()) {
    return invoke<DecisionSummary>("get_decision_card", { req });
  }
  return httpRequest<DecisionSummary>("/api/decision-card", {
    method: "POST",
    body: JSON.stringify(req),
  });
}

export async function listOrchestrationRuns(): Promise<OrchestrationRun[]> {
  if (isTauri()) {
    return invoke<OrchestrationRun[]>("list_orchestration_runs");
  }
  return httpRequest<OrchestrationRun[]>("/api/orchestration/runs");
}

export async function getOrchestrationRun(runId: string): Promise<OrchestrationRun> {
  if (isTauri()) {
    return invoke<OrchestrationRun>("get_orchestration_run", { runId });
  }
  return httpRequest<OrchestrationRun>(
    `/api/orchestration/runs/${encodeURIComponent(runId)}`,
  );
}

export async function startOrchestrationRun(
  req: OrchestrationRunRequest,
): Promise<OrchestrationRun> {
  if (isTauri()) {
    return invoke<OrchestrationRun>("start_orchestration_run", { req });
  }
  return httpRequest<OrchestrationRun>("/api/orchestration/runs", {
    method: "POST",
    body: JSON.stringify(req),
  });
}

export async function orchestrationAction(
  runId: string,
  req: OrchestrationActionRequest,
): Promise<OrchestrationRun> {
  if (isTauri()) {
    return invoke<OrchestrationRun>("orchestration_action", { runId, req });
  }
  return httpRequest<OrchestrationRun>(
    `/api/orchestration/runs/${encodeURIComponent(runId)}/action`,
    {
      method: "POST",
      body: JSON.stringify(req),
    },
  );
}

export async function listRaces(): Promise<RaceSession[]> {
  if (isTauri()) {
    return invoke<RaceSession[]>("list_races");
  }
  return httpRequest<RaceSession[]>("/api/races");
}

export async function dispatchRace(
  req: RaceDispatchRequest,
): Promise<RaceSession> {
  if (isTauri()) {
    return invoke<RaceSession>("dispatch_race", { req });
  }
  return httpRequest<RaceSession>("/api/races/dispatch", {
    method: "POST",
    body: JSON.stringify(req),
  });
}

export async function selectRaceWinner(
  raceId: string,
  req: RaceSelectWinnerRequest,
): Promise<RaceSession> {
  if (isTauri()) {
    return invoke<RaceSession>("select_race_winner", { raceId, req });
  }
  return httpRequest<RaceSession>(
    `/api/races/${encodeURIComponent(raceId)}/winner`,
    {
      method: "POST",
      body: JSON.stringify(req),
    },
  );
}

export async function runAdversarialVerify(
  req: AdversarialVerifyRequest,
): Promise<AdversarialGateResult> {
  if (isTauri()) {
    return invoke<AdversarialGateResult>("run_adversarial_verify", { req });
  }
  return httpRequest<AdversarialGateResult>("/api/adversarial/verify", {
    method: "POST",
    body: JSON.stringify(req),
  });
}

export async function listTasteRules(): Promise<TasteRule[]> {
  if (isTauri()) {
    return invoke<TasteRule[]>("list_taste_rules");
  }
  return httpRequest<TasteRule[]>("/api/taste/rules");
}

export async function compileTasteRules(
  minOccurrences?: number,
): Promise<TasteCompileReport> {
  if (isTauri()) {
    return invoke<TasteCompileReport>("compile_taste_rules", {
      minOccurrences: minOccurrences ?? null,
    });
  }
  return httpRequest<TasteCompileReport>("/api/taste/compile", {
    method: "POST",
    body: JSON.stringify({ min_occurrences: minOccurrences }),
  });
}

export async function decideTasteRule(
  id: string,
  req: TasteRuleDecisionRequest,
): Promise<TasteRule> {
  if (isTauri()) {
    return invoke<TasteRule>("decide_taste_rule", { id, req });
  }
  return httpRequest<TasteRule>(
    `/api/taste/rules/${encodeURIComponent(id)}/decision`,
    {
      method: "POST",
      body: JSON.stringify(req),
    },
  );
}

export async function recordTasteSignal(
  req: RecordTasteSignalRequest,
): Promise<TasteSignal> {
  if (isTauri()) {
    return invoke<TasteSignal>("record_taste_signal", { req });
  }
  return httpRequest<TasteSignal>("/api/taste/signals", {
    method: "POST",
    body: JSON.stringify(req),
  });
}

export async function listSpeculativeInbox(): Promise<SpeculativeItem[]> {
  if (isTauri()) {
    return invoke<SpeculativeItem[]>("list_speculative_inbox");
  }
  return httpRequest<SpeculativeItem[]>("/api/speculative/inbox");
}

export async function triggerSpeculative(
  req: TriggerSpeculativeRequest,
): Promise<SpeculativeItem | null> {
  if (isTauri()) {
    return invoke<SpeculativeItem | null>("trigger_speculative", { req });
  }
  return httpRequest<SpeculativeItem | null>("/api/speculative/trigger", {
    method: "POST",
    body: JSON.stringify(req),
  });
}

export async function discardSpeculativeItem(id: string): Promise<boolean> {
  if (isTauri()) {
    return invoke<boolean>("discard_speculative_item", { id });
  }
  return httpRequest<boolean>(
    `/api/speculative/${encodeURIComponent(id)}/discard`,
    { method: "POST" },
  );
}

export async function getSemanticGraph(params: {
  scope?: string;
  level?: SemanticLevel;
  focus?: string;
} = {}): Promise<SemanticGraph | null> {
  if (isTauri()) {
    return invoke<SemanticGraph | null>("get_semantic_graph", {
      scope: params.scope ?? null,
      level: params.level ?? null,
      focus: params.focus ?? null,
      includeStale: null,
    });
  }
  const qs = new URLSearchParams();
  if (params.scope) qs.set("scope", params.scope);
  if (params.level) qs.set("level", params.level);
  if (params.focus) qs.set("focus", params.focus);
  const suffix = qs.toString() ? `?${qs.toString()}` : "";
  try {
    return await httpRequest<SemanticGraph>(`/api/semantic-graph${suffix}`);
  } catch (err) {
    if (err instanceof Error && err.message.startsWith("HTTP 404")) return null;
    throw err;
  }
}

export async function buildSemanticGraph(req: {
  scope?: string;
  node_ids?: string[];
  summarize?: boolean;
  force?: boolean;
} = {}): Promise<SemanticGraph> {
  if (isTauri()) {
    return invoke<SemanticGraph>("build_semantic_graph", { req });
  }
  return httpRequest<SemanticGraph>("/api/semantic-graph/build", {
    method: "POST",
    body: JSON.stringify(req),
  });
}

export async function expandSemanticNode(
  nodeId: string,
  scope?: string,
): Promise<BranchGraph> {
  const req = { node_id: nodeId, scope: scope ?? null };
  if (isTauri()) {
    return invoke<BranchGraph>("expand_semantic_node", { req });
  }
  return httpRequest<BranchGraph>("/api/semantic-graph/expand", {
    method: "POST",
    body: JSON.stringify(req),
  });
}

export async function getCostSavings(): Promise<CostSavingsReport> {
  if (isTauri()) {
    return invoke<CostSavingsReport>("get_cost_savings");
  }
  return httpRequest<CostSavingsReport>("/api/cost-savings");
}

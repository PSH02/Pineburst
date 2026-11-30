import { useEffect, useSyncExternalStore } from "react";
import {
  approveTidyPlan as apiApproveTidyPlan,
  askQuestion as apiAskQuestion,
  compileTasteRules as apiCompileTasteRules,
  decideTasteRule as apiDecideTasteRule,
  deleteQaEntry as apiDeleteQaEntry,
  discardSpeculativeItem as apiDiscardSpeculativeItem,
  dispatchRace as apiDispatchRace,
  dispatchWorker,
  getCatalog,
  getDecisionCard as apiGetDecisionCard,
  getFile,
  getSnapshot,
  hideProject as apiHideProject,
  listWorkers,
  muteProactiveTrigger as apiMuteProactiveTrigger,
  pinProject as apiPinProject,
  pinQaEntry as apiPinQaEntry,
  postBoardMessage,
  createReview,
  recordTasteSignal as apiRecordTasteSignal,
  releaseLease as apiReleaseLease,
  removeWorker,
  rerunWorkerVerify,
  resetWorker,
  runAdversarialVerify as apiRunAdversarialVerify,
  runBurstCommand,
  selectRaceWinner as apiSelectRaceWinner,
  snoozeProactive as apiSnoozeProactive,
  subscribeEvents,
  switchProject as apiSwitchProject,
  switchWorkspace as apiSwitchWorkspace,
  toggleProactive as apiToggleProactive,
  toggleWorker,
  updateConfig as apiUpdateConfig,
  orchestrationAction as apiOrchestrationAction,
  startOrchestrationRun as apiStartOrchestrationRun,
} from "../lib/api";
import type {
  AdversarialGateResult,
  AdversarialVerifyRequest,
  AgentSession,
  AskRequest,
  BoardMessage,
  CostSavingsReport,
  CreateReviewRequest,
  DecisionCardRequest,
  DecisionSummary,
  ReviewItem,
  BoardPostRequest,
  BranchGraph,
  BurstWidget,
  CatalogSnapshot,
  CodeLocation,
  DispatchWorkerRequest,
  DispatchWorkerResponse,
  FilePayload,
  HubEvent,
  HubStateSnapshot,
  InlineNote,
  LineDiff,
  PineburstConfig,
  ProactiveStatus,
  ProactiveTriggerId,
  ProjectRegistrySnapshot,
  PulseCursor,
  QaContext,
  QaEntry,
  RaceDispatchRequest,
  RaceSelectWinnerRequest,
  RaceSession,
  RecordTasteSignalRequest,
  RerunVerifyRequest,
  ResourceLease,
  RunCommandRequest,
  SpeculativeItem,
  StreamRun,
  TasteCompileReport,
  TasteRule,
  TasteRuleDecisionRequest,
  TidyPlan,
  TrajectoryEvent,
  WorkerJob,
  WorkerPoolSnapshot,
  WorkerView,
  SemanticGraph,
  SemanticGraphProgress,
  OrchestrationAction,
  OrchestrationRun,
  OrchestrationRunRequest,
} from "../types/pineburst";

export type CenterMode = "code" | "branch" | "split";
export type HubFollowMode = "follow" | "pin";
export type ThemeMode = "dark" | "light";
export type HubTab = "agents" | "board" | "ask";
export type UiMode = "clean" | "workbench";

const THEME_STORAGE_KEY = "pineburst-theme";
const UI_MODE_STORAGE_KEY = "pineburst-ui-mode";

function readInitialUiMode(): UiMode {
  if (typeof window !== "undefined") {
    try {
      const stored = window.localStorage.getItem(UI_MODE_STORAGE_KEY);
      if (stored === "clean" || stored === "workbench") {
        return stored;
      }
    } catch {
      // ignore
    }
  }
  return "clean";
}

function readInitialTheme(): ThemeMode {
  if (typeof document !== "undefined") {
    const domTheme = document.documentElement.dataset.theme;
    if (domTheme === "light" || domTheme === "dark") {
      return domTheme;
    }
  }
  if (typeof window !== "undefined") {
    try {
      const stored = window.localStorage.getItem(THEME_STORAGE_KEY);
      if (stored === "light" || stored === "dark") {
        return stored;
      }
    } catch {
      // ignore storage access issues
    }
    if (window.matchMedia?.("(prefers-color-scheme: light)").matches) {
      return "light";
    }
  }
  return "dark";
}

function applyThemeToDom(theme: ThemeMode): void {
  if (typeof document === "undefined") return;
  document.documentElement.dataset.theme = theme;
  document.documentElement.classList.toggle("dark", theme === "dark");
  document.documentElement.style.colorScheme = theme;
}

const initialTheme = readInitialTheme();
applyThemeToDom(initialTheme);

export const DEFAULT_DESTRUCTIVE_PATTERNS = [
  "rm -rf",
  "git reset --hard",
  "git push -f",
  "git push --force",
  "DROP TABLE",
  "mkfs",
  "dd if=",
  "chmod -R 777",
  "sudo ",
];

export interface HubStoreState {
  theme: ThemeMode;
  uiMode: UiMode;
  connected: boolean;
  error: string | null;
  workspaceRoot: string;
  hubPort: number;
  agents: AgentSession[];
  selectedAgentId: string | null;
  followMode: HubFollowMode;
  centerMode: CenterMode;
  history: CodeLocation[];
  activeLocation: CodeLocation | null;
  activeFile: FilePayload | null;
  pulses: PulseCursor[];
  diffs: Record<string, LineDiff[]>;
  worktreeRevision: boolean;
  worktreeDiffs: Record<string, Record<string, LineDiff[]>>;
  notes: Record<string, InlineNote[]>;
  activeBranch: BranchGraph | null;
  /** Latest Semantic Tree Graph per scope, pushed by `semantic_graph_updated` events. */
  semanticGraphs: Record<string, SemanticGraph>;
  semanticProgress: SemanticGraphProgress | null;
  widgets: BurstWidget[];
  streams: StreamRun[];
  activeStreamId: string | null;
  streamDrawerOpen: boolean;
  burstCollapsed: boolean;
  burstManuallyCollapsed: boolean;
  board: BoardMessage[];
  reviews: ReviewItem[];
  focusedJobId: string | null;
  trajectory: TrajectoryEvent[];
  replayEvent: TrajectoryEvent | null;
  workerPool: WorkerPoolSnapshot;
  qaHistory: QaEntry[];
  leases: ResourceLease[];
  catalog: CatalogSnapshot | null;
  proactiveStatus: ProactiveStatus | null;
  activePlaybook: string | null;
  projectRegistry: ProjectRegistrySnapshot;
  askContext: QaContext | null;
  askFocusNonce: number;
  activeHubTab: HubTab;
  races: RaceSession[];
  orchestrationRuns: OrchestrationRun[];
  tasteRules: TasteRule[];
  speculativeInbox: SpeculativeItem[];
  costSavings: CostSavingsReport | null;
  config: PineburstConfig;
  pendingDestructive: RunCommandRequest | null;
  commandError: string | null;
}

const DEFAULT_WORKER_POOL: WorkerPoolSnapshot = {
  enabled: true,
  workers: [],
  jobs: [],
};

const DEFAULT_PROJECT_REGISTRY: ProjectRegistrySnapshot = {
  active_project_id: null,
  projects: [],
};

const initialState: HubStoreState = {
  theme: initialTheme,
  uiMode: readInitialUiMode(),
  connected: false,
  error: null,
  workspaceRoot: "",
  hubPort: 47831,
  agents: [],
  selectedAgentId: null,
  followMode: "follow",
  centerMode: "code",
  history: [],
  activeLocation: null,
  activeFile: null,
  pulses: [],
  diffs: {},
  worktreeRevision: false,
  worktreeDiffs: {},
  notes: {},
  activeBranch: null,
  semanticGraphs: {},
  semanticProgress: null,
  widgets: [],
  streams: [],
  activeStreamId: null,
  streamDrawerOpen: false,
  burstCollapsed: true,
  burstManuallyCollapsed: false,
  board: [],
  reviews: [],
  focusedJobId: null,
  trajectory: [],
  replayEvent: null,
  workerPool: DEFAULT_WORKER_POOL,
  qaHistory: [],
  leases: [],
  catalog: null,
  proactiveStatus: null,
  activePlaybook: null,
  projectRegistry: DEFAULT_PROJECT_REGISTRY,
  askContext: null,
  askFocusNonce: 0,
  activeHubTab: "agents",
  races: [],
  orchestrationRuns: [],
  tasteRules: [],
  speculativeInbox: [],
  costSavings: null,
  config: {
    presets: [],
    lsp: {},
    hooks: { enabled: false, auto_follow: false, destructive_patterns: [] },
  },
  pendingDestructive: null,
  commandError: null,
};

let storeState: HubStoreState = initialState;
let fileLoadCounter = 0;
const listeners = new Set<() => void>();

function setStore(updater: (prev: HubStoreState) => HubStoreState): void {
  storeState = updater(storeState);
  listeners.forEach((l) => l());
}

export function interpolateCommand(
  command: string,
  inputs?: Record<string, unknown> | null,
): string {
  if (!inputs) return command;
  let result = command;
  for (const [key, rawValue] of Object.entries(inputs)) {
    if (rawValue === undefined || rawValue === null) continue;
    const val = String(rawValue);
    result = result.replaceAll(`{{${key}}}`, val);
    result = result.replaceAll(`{${key}}`, val);
  }
  return result;
}

export function findMatchedDestructivePattern(
  command: string,
  extraPatterns: string[] = [],
): string | null {
  const normalized = command.toLowerCase();
  const allPatterns = [...DEFAULT_DESTRUCTIVE_PATTERNS, ...extraPatterns];
  for (const pattern of allPatterns) {
    const trimmed = pattern.trim();
    if (!trimmed) continue;
    if (normalized.includes(trimmed.toLowerCase())) {
      return pattern;
    }
  }
  // Check regex variants like `rm -fr` or `git push ... --force`
  if (/\brm\s+-[a-zA-Z]*r[a-zA-Z]*f|\brm\s+-[a-zA-Z]*f[a-zA-Z]*r/i.test(command)) {
    return "rm -rf";
  }
  if (/\bgit\s+push\b[^\n]*(\s-f\b|--force\b)/i.test(command)) {
    return "git push --force";
  }
  return null;
}

function noteDedupeKey(note: InlineNote): string {
  return `${note.agent_id}::${note.path}::${note.start_line}::${note.end_line}::${note.title ?? ""}::${note.note}`;
}

function mergeFileWithLiveState(file: FilePayload, state: HubStoreState): FilePayload {
  const effectiveWorktree = file.worktree_path ?? state.workspaceRoot;
  const livePulses = state.pulses.filter(
    (p) =>
      p.path === file.path &&
      (!file.worktree_path ||
        !p.worktree_path ||
        p.worktree_path === file.worktree_path),
  );
  const pulseMap = new Map<string, PulseCursor>();
  for (const p of file.pulses) {
    pulseMap.set(p.agent_id, p);
  }
  for (const p of livePulses) {
    pulseMap.set(p.agent_id, p);
  }

  const worktreeDiffsForFile = effectiveWorktree
    ? state.worktreeDiffs[effectiveWorktree]?.[file.path]
    : undefined;
  const isMainWorkspace =
    !file.worktree_path || file.worktree_path === state.workspaceRoot;
  const liveDiffs =
    worktreeDiffsForFile ??
    (isMainWorkspace ? (state.diffs[file.path] ?? file.diffs) : file.diffs);

  const liveNotes = state.notes[file.path] ?? file.notes;

  const noteMap = new Map<string, InlineNote>();
  for (const n of file.notes) {
    noteMap.set(noteDedupeKey(n), n);
  }
  for (const n of liveNotes) {
    if (
      file.worktree_path &&
      n.worktree_path &&
      n.worktree_path !== file.worktree_path
    ) {
      continue;
    }
    const key = noteDedupeKey(n);
    if (!noteMap.has(key)) {
      noteMap.set(key, n);
    }
  }

  return {
    ...file,
    pulses: Array.from(pulseMap.values()),
    diffs: liveDiffs,
    notes: Array.from(noteMap.values()),
  };
}

function upsertStreamRun(streams: StreamRun[], incoming: StreamRun): StreamRun[] {
  const idx = streams.findIndex((s) => s.run_id === incoming.run_id);
  if (idx < 0) {
    return [incoming, ...streams];
  }
  const existing = streams[idx];
  const merged: StreamRun = {
    ...incoming,
    status: existing.status !== "running" ? existing.status : incoming.status,
    exit_code: existing.exit_code ?? incoming.exit_code,
    finished_at: existing.finished_at ?? incoming.finished_at,
    chunks:
      existing.chunks.length >= incoming.chunks.length
        ? existing.chunks
        : incoming.chunks,
  };
  return streams.map((s, i) => (i === idx ? merged : s));
}

function upsertOrchestrationRun(
  runs: OrchestrationRun[],
  incoming: OrchestrationRun,
): OrchestrationRun[] {
  const idx = runs.findIndex((r) => r.run_id === incoming.run_id);
  const next =
    idx >= 0
      ? runs.map((r, i) => (i === idx ? incoming : r))
      : [incoming, ...runs];
  return next
    .sort((a, b) => b.created_at.localeCompare(a.created_at))
    .slice(0, 50);
}

function sortAndCapWorkerJobs(jobs: WorkerJob[]): WorkerJob[] {
  return [...jobs]
    .sort((a, b) => {
      const timeA = Date.parse(a.started_at);
      const timeB = Date.parse(b.started_at);
      if (!Number.isNaN(timeA) && !Number.isNaN(timeB) && timeB !== timeA) {
        return timeB - timeA;
      }
      return b.started_at.localeCompare(a.started_at);
    })
    .slice(0, 100);
}

function jobStream(job: WorkerJob): string | null {
  return (job.status === "failed"
    ? job.verify_stream_id ?? job.stream_run_id
    : job.stream_run_id ?? job.verify_stream_id) ?? null;
}

function jobPath(job: WorkerJob): string | null {
  return job.changed_files[0] ?? job.related_path ?? null;
}

function openJobFile(job: WorkerJob) {
  const path = jobPath(job);
  if (path) hubActions.jumpToLocation({
    path,
    agent_id: job.worktree_path ? undefined : "hub",
    worktree_path: job.land_status === "landed" || job.land_status === "discarded" ? undefined : job.worktree_path ?? undefined,
    branch_name: job.branch_name ?? undefined,
  });
}

function upsertWorkerJob(jobs: WorkerJob[], incoming: WorkerJob): WorkerJob[] {
  const idx = jobs.findIndex((j) => j.job_id === incoming.job_id);
  const next =
    idx >= 0
      ? jobs.map((j, i) => (i === idx ? incoming : j))
      : [incoming, ...jobs];
  return sortAndCapWorkerJobs(next);
}

function upsertWorkerView(
  workers: WorkerView[],
  incoming: WorkerView,
): WorkerView[] {
  const idx = workers.findIndex((w) => w.id === incoming.id);
  if (idx >= 0) {
    return workers.map((w, i) => (i === idx ? incoming : w));
  }
  return [...workers, incoming];
}

function normalizeWorkerPool(pool?: WorkerPoolSnapshot | null): WorkerPoolSnapshot {
  if (!pool) return DEFAULT_WORKER_POOL;
  return {
    enabled: pool.enabled,
    default_verify_cmd: pool.default_verify_cmd ?? null,
    workers: pool.workers,
    jobs: sortAndCapWorkerJobs(pool.jobs),
  };
}

function upsertQaEntry(entries: QaEntry[], incoming: QaEntry): QaEntry[] {
  const idx = entries.findIndex((q) => q.id === incoming.id);
  if (idx < 0) {
    return [incoming, ...entries];
  }
  const existing = entries[idx];
  const merged: QaEntry =
    incoming.status === "streaming" &&
    existing.answer.length > incoming.answer.length
      ? { ...incoming, answer: existing.answer }
      : incoming;
  return entries.map((q, i) => (i === idx ? merged : q));
}

function appendQaChunk(
  entries: QaEntry[],
  id: string,
  chunk: string,
): QaEntry[] {
  if (!chunk) return entries;
  return entries.map((q) =>
    q.id === id ? { ...q, answer: q.answer + chunk } : q,
  );
}

function applySnapshot(snap: HubStateSnapshot): void {
  setStore((prev) => {
    const workspaceChanged =
      prev.workspaceRoot !== "" && prev.workspaceRoot !== snap.workspace_root;
    return {
      ...prev,
      connected: true,
      error: null,
      workspaceRoot: snap.workspace_root,
      hubPort: snap.hub_port,
      agents: snap.agents,
      history: snap.history,
      activeLocation: snap.active_location,
      activeFile:
        workspaceChanged && !snap.active_location ? null : prev.activeFile,
      pulses: snap.pulses,
      diffs: snap.diffs,
      worktreeDiffs: snap.worktree_diffs ?? {},
      notes: snap.notes,
      activeBranch: snap.active_branch,
      widgets: snap.widgets,
      burstCollapsed:
        snap.widgets.length > 0 && !prev.burstManuallyCollapsed
          ? false
          : prev.burstCollapsed,
      streams: snap.streams,
      activeStreamId: workspaceChanged
        ? (snap.streams[0]?.run_id ?? null)
        : (prev.activeStreamId ?? snap.streams[0]?.run_id ?? null),
      board: snap.board ?? [],
      reviews: snap.reviews ?? [],
      focusedJobId: workspaceChanged ? null : prev.focusedJobId,
      trajectory: (snap.trajectory ?? []).slice(-1000),
      workerPool: normalizeWorkerPool(snap.worker_pool),
      qaHistory: snap.qa_history ?? [],
      leases: snap.leases ?? [],
      catalog: workspaceChanged ? null : prev.catalog,
      proactiveStatus: snap.proactive_status ?? null,
      activePlaybook: snap.active_playbook ?? null,
      projectRegistry: snap.project_registry ?? DEFAULT_PROJECT_REGISTRY,
      races: snap.races ?? [],
      orchestrationRuns: snap.orchestration_runs ?? [],
      tasteRules: snap.taste_rules ?? [],
      speculativeInbox: snap.speculative_inbox ?? [],
      costSavings: snap.cost_savings ?? null,
      config: snap.config,
    };
  });
}

async function loadActiveFile(
  path: string,
  agentId?: string,
  worktreePath?: string,
): Promise<void> {
  const seq = ++fileLoadCounter;
  try {
    const file = await getFile(path, agentId, worktreePath);
    if (seq !== fileLoadCounter) return;
    setStore((prev) => ({
      ...prev,
      activeFile: mergeFileWithLiveState(file, prev),
    }));
  } catch {
    // file may be unavailable or outside workspace
  }
}

function applyEvent(event: HubEvent): void {
  switch (event.type) {
    case "agent_updated":
      setStore((prev) => {
        const idx = prev.agents.findIndex((a) => a.id === event.payload.id);
        const agents =
          idx >= 0
            ? prev.agents.map((a, i) => (i === idx ? event.payload : a))
            : [event.payload, ...prev.agents];
        return { ...prev, connected: true, agents };
      });
      break;

    case "location_opened": {
      const { location, focus } = event.payload;
      let shouldFollow = false;

      setStore((prev) => {
        shouldFollow =
          prev.focusedJobId === null && prev.followMode === "follow" &&
          (prev.selectedAgentId === null ||
            prev.selectedAgentId === location.agent_id);

        let nextNotes = prev.notes;
        let nextActiveFile = prev.activeFile;

        if (location.note && location.note.trim().length > 0) {
          const syntheticNote: InlineNote = {
            id: `${location.agent_id}:${location.path}:${location.start_line}:${location.opened_at}`,
            path: location.path,
            start_line: location.start_line,
            end_line: Math.max(location.end_line, location.start_line),
            title: location.title,
            note: location.note,
            agent_id: location.agent_id,
            agent_name: location.agent_name,
            agent_color: location.agent_color,
            agent_avatar: location.agent_avatar ?? null,
            created_at: location.opened_at,
            worktree_path: location.worktree_path ?? null,
            branch_name: location.branch_name ?? null,
          };
          const syntheticKey = noteDedupeKey(syntheticNote);
          const existingForPath = prev.notes[location.path] ?? [];
          const alreadyExists = existingForPath.some(
            (n) => noteDedupeKey(n) === syntheticKey,
          );
          if (!alreadyExists) {
            const updatedForPath = [...existingForPath, syntheticNote];
            nextNotes = { ...prev.notes, [location.path]: updatedForPath };
            if (
              prev.activeFile &&
              prev.activeFile.path === location.path &&
              (!prev.activeFile.worktree_path ||
                !location.worktree_path ||
                prev.activeFile.worktree_path === location.worktree_path) &&
              !prev.activeFile.notes.some(
                (n) => noteDedupeKey(n) === syntheticKey,
              )
            ) {
              nextActiveFile = {
                ...prev.activeFile,
                notes: [...prev.activeFile.notes, syntheticNote],
              };
            }
          }
        }

        const nextCenterMode: CenterMode =
          shouldFollow && focus && prev.centerMode === "branch"
            ? "code"
            : prev.centerMode;

        return {
          ...prev,
          connected: true,
          history: [location, ...prev.history].slice(0, 200),
          notes: nextNotes,
          activeLocation: shouldFollow ? location : prev.activeLocation,
          activeFile: nextActiveFile,
          centerMode: nextCenterMode,
        };
      });

      if (shouldFollow) {
        void loadActiveFile(
          location.path,
          location.agent_id,
          location.worktree_path ?? undefined,
        );
      }
      break;
    }

    case "pulse_updated":
      setStore((prev) => {
        const pulse = event.payload;
        const idx = prev.pulses.findIndex((p) => p.agent_id === pulse.agent_id);
        const pulses =
          idx >= 0
            ? prev.pulses.map((p, i) => (i === idx ? pulse : p))
            : [pulse, ...prev.pulses];

        let activeFile = prev.activeFile;
        if (activeFile) {
          const filtered = activeFile.pulses.filter(
            (p) => p.agent_id !== pulse.agent_id,
          );
          activeFile = {
            ...activeFile,
            pulses:
              pulse.path === activeFile.path
                ? [...filtered, pulse]
                : filtered,
          };
        }

        return { ...prev, connected: true, pulses, activeFile };
      });
      break;

    case "file_diff_updated":
      setStore((prev) => {
        const isMainActive =
          prev.activeFile !== null &&
          prev.activeFile.path === event.payload.path &&
          (!prev.activeFile.worktree_path ||
            prev.activeFile.worktree_path === prev.workspaceRoot);
        return {
          ...prev,
          connected: true,
          diffs: { ...prev.diffs, [event.payload.path]: event.payload.diffs },
          activeFile: isMainActive
            ? { ...prev.activeFile!, diffs: event.payload.diffs }
            : prev.activeFile,
        };
      });
      break;

    case "worktree_updated":
      setStore((prev) => ({ ...prev, worktreeRevision: !prev.worktreeRevision }));
      break;

    case "worktree_diff_updated": {
      const { worktree_path, path, diffs } = event.payload;
      setStore((prev) => {
        const existingWt = prev.worktreeDiffs[worktree_path] ?? {};
        const nextWorktreeDiffs = {
          ...prev.worktreeDiffs,
          [worktree_path]: {
            ...existingWt,
            [path]: diffs,
          },
        };
        const activeMatches =
          prev.activeFile !== null &&
          prev.activeFile.path === path &&
          (prev.activeFile.worktree_path ?? prev.workspaceRoot) ===
            worktree_path;
        return {
          ...prev,
          connected: true,
          worktreeDiffs: nextWorktreeDiffs,
          activeFile: activeMatches
            ? { ...prev.activeFile!, diffs }
            : prev.activeFile,
        };
      });
      break;
    }

    case "branch_updated":
      setStore((prev) => ({
        ...prev,
        connected: true,
        activeBranch: event.payload,
        centerMode:
          prev.focusedJobId === null && prev.followMode === "follow" && prev.centerMode === "code"
            ? "branch"
            : prev.centerMode,
      }));
      break;

    case "semantic_graph_updated": {
      const progress = event.payload;
      setStore((prev) => ({
        ...prev,
        semanticProgress: progress.phase === "done" || progress.phase === "stale" ? null : progress,
        semanticGraphs: progress.graph
          ? { ...prev.semanticGraphs, [progress.scope]: progress.graph }
          : prev.semanticGraphs,
      }));
      break;
    }

    case "burst_updated":
      setStore((prev) => {
        const idx = prev.widgets.findIndex(
          (w) => w.widget_id === event.payload.widget_id,
        );
        const widgets =
          idx >= 0
            ? prev.widgets.map((w, i) => (i === idx ? event.payload : w))
            : [event.payload, ...prev.widgets];
        return {
          ...prev,
          connected: true,
          widgets,
          burstCollapsed: prev.burstManuallyCollapsed
            ? prev.burstCollapsed
            : false,
        };
      });
      break;

    case "burst_removed":
      setStore((prev) => {
        const widgets = prev.widgets.filter(
          (w) => w.widget_id !== event.payload.widget_id,
        );
        return {
          ...prev,
          connected: true,
          widgets,
          burstCollapsed:
            widgets.length === 0 ? true : prev.burstCollapsed,
        };
      });
      break;

    case "stream_started":
      setStore((prev) => {
        const focused = prev.workerPool.jobs.find((job) => job.job_id === prev.focusedJobId);
        const worker = focused && prev.workerPool.workers.find((worker) => worker.id === focused.worker_id);
        const show = !focused || event.payload.label === `Land · ${worker?.display_name ?? focused.worker_id}`;
        return {
          ...prev,
          connected: true,
          streams: upsertStreamRun(prev.streams, event.payload),
          activeStreamId: show ? event.payload.run_id : prev.activeStreamId,
          streamDrawerOpen: show || prev.streamDrawerOpen,
        };
      });
      break;

    case "stream_chunk":
      setStore((prev) => ({
        ...prev,
        connected: true,
        streams: prev.streams.map((s) =>
          s.run_id === event.payload.run_id
            ? { ...s, chunks: [...s.chunks, event.payload] }
            : s,
        ),
      }));
      break;

    case "stream_finished":
      setStore((prev) => ({
        ...prev,
        connected: true,
        streams: prev.streams.map((s) =>
          s.run_id === event.payload.run_id
            ? {
                ...s,
                status: event.payload.status,
                exit_code: event.payload.exit_code,
                finished_at: event.payload.finished_at,
              }
            : s,
        ),
      }));
      break;

    case "board_posted":
    case "board_message_updated":
      setStore((prev) => {
        const index = prev.board.findIndex((item) => item.id === event.payload.id);
        const board = index < 0
          ? [...prev.board, event.payload]
          : prev.board.map((item, i) => i === index ? event.payload : item);
        return { ...prev, connected: true, board };
      });
      break;

    case "reviews_updated":
      setStore((prev) => ({ ...prev, reviews: event.payload }));
      break;

    case "trajectory_recorded":
      setStore((prev) => {
        if (prev.trajectory.some((t) => t.id === event.payload.id)) {
          return { ...prev, connected: true };
        }
        return {
          ...prev,
          connected: true,
          trajectory: [...prev.trajectory, event.payload].slice(-1000),
        };
      });
      break;

    case "config_updated":
      setStore((prev) => {
        const nextProactiveEnabled = event.payload.proactive?.enabled;
        const nextProactiveStatus =
          prev.proactiveStatus && nextProactiveEnabled !== undefined
            ? { ...prev.proactiveStatus, enabled: nextProactiveEnabled }
            : prev.proactiveStatus;
        const branchAllowed = Boolean(
          event.payload.hooks?.enabled ||
            event.payload.librarian?.enabled ||
            prev.activeBranch,
        );
        return {
          ...prev,
          connected: true,
          config: event.payload,
          proactiveStatus: nextProactiveStatus,
          centerMode:
            !branchAllowed && prev.centerMode !== "code"
              ? "code"
              : prev.centerMode,
        };
      });
      break;

    case "worker_pool_updated":
      setStore((prev) => ({
        ...prev,
        connected: true,
        workerPool: normalizeWorkerPool(event.payload),
      }));
      break;

    case "worker_job_updated": {
      const job = event.payload;
      const previous = storeState.workerPool.jobs.find((item) => item.job_id === job.job_id);
      const focused = storeState.focusedJobId === job.job_id;
      const streamChanged = !previous || jobStream(previous) !== jobStream(job);
      setStore((prev) => ({
        ...prev,
        connected: true,
        activeStreamId: focused && streamChanged ? (jobStream(job) ?? prev.activeStreamId) : prev.activeStreamId,
        workerPool: {
          ...prev.workerPool,
          jobs: upsertWorkerJob(prev.workerPool.jobs, job),
        },
      }));
      if (focused && (jobPath(job) !== (previous && jobPath(previous)) || job.land_status !== previous?.land_status)) {
        openJobFile(job);
      }
      break;
    }

    case "ask_started":
      setStore((prev) => ({
        ...prev,
        connected: true,
        qaHistory: upsertQaEntry(prev.qaHistory, event.payload),
      }));
      break;

    case "ask_chunk":
      setStore((prev) => ({
        ...prev,
        connected: true,
        qaHistory: appendQaChunk(
          prev.qaHistory,
          event.payload.id,
          event.payload.chunk,
        ),
      }));
      break;

    case "ask_finished":
      setStore((prev) => ({
        ...prev,
        connected: true,
        qaHistory: upsertQaEntry(prev.qaHistory, event.payload),
      }));
      break;

    case "ask_deleted":
      setStore((prev) => ({
        ...prev,
        connected: true,
        qaHistory: prev.qaHistory.filter((q) => q.id !== event.payload.id),
      }));
      break;

    case "workspace_changed":
      setStore((prev) => ({
        ...prev,
        connected: true,
        workspaceRoot: event.payload.workspace_root,
        focusedJobId: null,
        reviews: [],
        activeFile:
          prev.workspaceRoot !== event.payload.workspace_root
            ? null
            : prev.activeFile,
      }));
      void hubActions.refreshSnapshot();
      break;

    case "leases_updated":
      setStore((prev) => ({
        ...prev,
        connected: true,
        leases: event.payload,
      }));
      break;

    case "proactive_status_updated":
      setStore((prev) => ({
        ...prev,
        connected: true,
        proactiveStatus: event.payload,
      }));
      break;

    case "project_registry_updated":
      setStore((prev) => ({
        ...prev,
        connected: true,
        projectRegistry: event.payload,
      }));
      break;

    case "catalog_updated":
      setStore((prev) => ({
        ...prev,
        connected: true,
        catalog: event.payload,
      }));
      break;

    case "race_updated":
      setStore((prev) => {
        const idx = prev.races.findIndex((r) => r.race_id === event.payload.race_id);
        const races =
          idx >= 0
            ? prev.races.map((r, i) => (i === idx ? event.payload : r))
            : [event.payload, ...prev.races];
        return {
          ...prev,
          connected: true,
          races: races.slice(0, 50),
          burstCollapsed: prev.burstManuallyCollapsed ? prev.burstCollapsed : false,
        };
      });
      break;

    case "orchestration_updated":
      setStore((prev) => ({
        ...prev,
        connected: true,
        orchestrationRuns: upsertOrchestrationRun(prev.orchestrationRuns, event.payload),
      }));
      break;

    case "taste_rules_updated":
      setStore((prev) => ({
        ...prev,
        connected: true,
        tasteRules: event.payload,
      }));
      break;

    case "speculative_inbox_updated":
      setStore((prev) => ({
        ...prev,
        connected: true,
        speculativeInbox: event.payload,
      }));
      break;

    case "cost_savings_updated":
      setStore((prev) => ({
        ...prev,
        connected: true,
        costSavings: event.payload,
      }));
      break;
  }
}

export interface JumpToLocationParams {
  path: string;
  start_line?: number;
  end_line?: number;
  title?: string | null;
  note?: string | null;
  agent_id?: string;
  worktree_path?: string | null;
  branch_name?: string | null;
}

export const hubActions = {
  setTheme(theme: ThemeMode) {
    applyThemeToDom(theme);
    if (typeof window !== "undefined") {
      try {
        window.localStorage.setItem(THEME_STORAGE_KEY, theme);
      } catch {
        // ignore storage access issues
      }
    }
    setStore((prev) => (prev.theme === theme ? prev : { ...prev, theme }));
  },

  toggleTheme() {
    const next: ThemeMode = storeState.theme === "dark" ? "light" : "dark";
    hubActions.setTheme(next);
  },

  setSelectedAgentId(agentId: string | null) {
    let targetPath: string | null = null;
    let agentWorktree: string | undefined;
    setStore((prev) => {
      targetPath = prev.activeFile?.path ?? prev.activeLocation?.path ?? null;
      if (agentId) {
        const agent = prev.agents.find((a) => a.id === agentId);
        agentWorktree = agent?.worktree_path ?? undefined;
      }
      return { ...prev, selectedAgentId: agentId };
    });
    if (targetPath) {
      void loadActiveFile(targetPath, agentId ?? undefined, agentWorktree);
    }
  },

  setFollowMode(followMode: HubFollowMode) {
    setStore((prev) => ({ ...prev, followMode }));
  },

  setCenterMode(centerMode: CenterMode) {
    setStore((prev) => ({ ...prev, centerMode }));
  },

  focusJob(jobId: string | null) {
    if (jobId === null) {
      setStore((prev) => ({ ...prev, focusedJobId: null }));
      return;
    }
    const job = storeState.workerPool.jobs.find((item) => item.job_id === jobId);
    if (!job) return;
    const runId = jobStream(job);
    setStore((prev) => ({
      ...prev,
      focusedJobId: jobId,
      replayEvent: null,
      activeStreamId: runId,
      streamDrawerOpen: runId !== null || prev.streamDrawerOpen,
    }));
    openJobFile(job);
  },

  async addReview(request: CreateReviewRequest): Promise<ReviewItem> {
    const workspace = storeState.workspaceRoot;
    const item = await createReview(request);
    setStore((prev) => prev.workspaceRoot === workspace && !prev.reviews.some((review) => review.id === item.id)
      ? { ...prev, reviews: [...prev.reviews, item] }
      : prev);
    return item;
  },

  setActiveStreamId(runId: string | null) {
    setStore((prev) => ({ ...prev, activeStreamId: runId }));
  },

  setStreamDrawerOpen(open: boolean) {
    setStore((prev) => ({ ...prev, streamDrawerOpen: open }));
  },

  setBurstCollapsed(collapsed: boolean) {
    setStore((prev) => ({
      ...prev,
      burstCollapsed: collapsed,
      burstManuallyCollapsed: collapsed,
    }));
  },

  selectLocation(location: CodeLocation) {
    setStore((prev) => ({
      ...prev,
      activeLocation: location,
      centerMode: prev.centerMode === "branch" ? "code" : prev.centerMode,
    }));
    void loadActiveFile(
      location.path,
      location.agent_id,
      location.worktree_path ?? undefined,
    );
  },

  jumpToLocation(params: JumpToLocationParams) {
    const startLine = Math.max(1, params.start_line ?? 1);
    const endLine = Math.max(startLine, params.end_line ?? startLine);
    let resolvedAgentId = params.agent_id;
    let resolvedWorktree = params.worktree_path ?? undefined;

    setStore((prev) => {
      const matchedAgent = params.agent_id
        ? prev.agents.find((a) => a.id === params.agent_id)
        : undefined;
      resolvedAgentId = params.agent_id ?? matchedAgent?.id;
      resolvedWorktree =
        params.worktree_path ?? matchedAgent?.worktree_path ?? undefined;

      const syntheticLocation: CodeLocation = {
        path: params.path,
        start_line: startLine,
        end_line: endLine,
        title: params.title ?? null,
        note: params.note ?? null,
        agent_id: resolvedAgentId ?? "hub",
        agent_name: matchedAgent?.name ?? resolvedAgentId ?? "Hub",
        agent_color: matchedAgent?.color ?? "#10b981",
        agent_avatar: matchedAgent?.avatar ?? null,
        opened_at: new Date().toISOString(),
        worktree_path: resolvedWorktree ?? null,
        branch_name: params.branch_name ?? matchedAgent?.branch_name ?? null,
      };
      return {
        ...prev,
        activeLocation: syntheticLocation,
        centerMode: prev.centerMode === "branch" ? "code" : prev.centerMode,
      };
    });

    void loadActiveFile(params.path, resolvedAgentId, resolvedWorktree);
  },

  async postBoard(req: BoardPostRequest): Promise<BoardMessage> {
    const created = await postBoardMessage(req);
    setStore((prev) => {
      if (prev.board.some((m) => m.id === created.id)) {
        return prev;
      }
      return {
        ...prev,
        board: [...prev.board, created],
      };
    });
    return created;
  },

  setReplayEvent(ev: TrajectoryEvent | null) {
    if (!ev) {
      setStore((prev) => ({ ...prev, replayEvent: null }));
      return;
    }

    const startLine = Math.max(1, ev.start_line);
    const endLine = Math.max(startLine, ev.end_line);
    setStore((prev) => {
      const matchedAgent = prev.agents.find((a) => a.id === ev.agent_id);
      const replayLocation: CodeLocation = {
        path: ev.path,
        start_line: startLine,
        end_line: endLine,
        title: ev.title ?? ev.symbol_name,
        note: null,
        agent_id: ev.agent_id,
        agent_name: ev.agent_name || matchedAgent?.name || ev.agent_id,
        agent_color: ev.agent_color || matchedAgent?.color || "#10b981",
        agent_avatar: ev.agent_avatar || matchedAgent?.avatar || null,
        opened_at: ev.timestamp,
        worktree_path: ev.worktree_path ?? matchedAgent?.worktree_path ?? null,
        branch_name: ev.branch_name ?? matchedAgent?.branch_name ?? null,
      };
      return {
        ...prev,
        replayEvent: ev,
        activeLocation: replayLocation,
      };
    });
    void loadActiveFile(
      ev.path,
      ev.agent_id,
      ev.worktree_path ?? undefined,
    );
  },

  clearFinishedStreams() {
    setStore((prev) => {
      const streams = prev.streams.filter((s) => s.status === "running");
      const activeStillExists = streams.some(
        (s) => s.run_id === prev.activeStreamId,
      );
      return {
        ...prev,
        streams,
        activeStreamId: activeStillExists
          ? prev.activeStreamId
          : streams[0]?.run_id ?? null,
      };
    });
  },

  clearCommandError() {
    setStore((prev) => ({ ...prev, commandError: null }));
  },

  async loadCatalog(refresh = false): Promise<CatalogSnapshot | null> {
    try {
      const cat = await getCatalog(refresh);
      setStore((prev) => ({ ...prev, catalog: cat }));
      return cat;
    } catch {
      return null;
    }
  },

  async refreshSnapshot(): Promise<void> {
    try {
      const snap = await getSnapshot();
      applySnapshot(snap);
      if (snap.active_location) {
        await loadActiveFile(
          snap.active_location.path,
          snap.active_location.agent_id,
          snap.active_location.worktree_path ?? undefined,
        );
      } else if (!storeState.activeFile) {
        const firstDiffPath = Object.entries(snap.diffs ?? {}).find(
          ([, lines]) => lines.length > 0,
        )?.[0];
        if (firstDiffPath) {
          this.jumpToLocation({
            path: firstDiffPath,
            start_line: 1,
            end_line: 1,
          });
        }
      }
      if (!storeState.catalog) {
        void this.loadCatalog(false);
      }
    } catch (err: unknown) {
      setStore((prev) => ({
        ...prev,
        connected: false,
        error: err instanceof Error ? err.message : String(err),
      }));
    }
  },

  async requestRunCommand(req: RunCommandRequest): Promise<void> {
    const resolvedCommand = interpolateCommand(req.command, req.inputs);
    const resolvedReq: RunCommandRequest = {
      ...req,
      command: resolvedCommand,
    };

    const matchedPattern = findMatchedDestructivePattern(
      resolvedCommand,
      storeState.config.hooks.destructive_patterns,
    );
    const needsConfirm = Boolean(req.destructive || matchedPattern);

    if (needsConfirm && !req.confirmed) {
      setStore((prev) => ({
        ...prev,
        pendingDestructive: { ...resolvedReq, destructive: true },
        commandError: null,
      }));
      return;
    }

    try {
      setStore((prev) => ({ ...prev, commandError: null }));
      const run = await runBurstCommand(resolvedReq);
      setStore((prev) => ({
        ...prev,
        streams: upsertStreamRun(prev.streams, run),
        activeStreamId: run.run_id,
        streamDrawerOpen: true,
      }));
    } catch (err: unknown) {
      const message = err instanceof Error ? err.message : String(err);
      if (message.includes("CONFIRMATION_REQUIRED") && !resolvedReq.confirmed) {
        setStore((prev) => ({
          ...prev,
          pendingDestructive: { ...resolvedReq, destructive: true },
          commandError: null,
        }));
        return;
      }
      setStore((prev) => ({
        ...prev,
        commandError: message,
        streamDrawerOpen: true,
      }));
    }
  },

  cancelPendingDestructive() {
    const denied = storeState.pendingDestructive;
    setStore((prev) => ({ ...prev, pendingDestructive: null }));
    if (denied?.command) {
      void apiRecordTasteSignal({
        kind: "destructive_denied",
        summary: `Denied destructive command: ${denied.command}`,
        snippet: denied.command,
        tags: ["destructive_denied"],
      }).catch(() => {
        // ignore if offline
      });
    }
  },

  async confirmPendingDestructive(): Promise<void> {
    const pending = storeState.pendingDestructive;
    if (!pending) return;
    setStore((prev) => ({ ...prev, pendingDestructive: null }));
    await hubActions.requestRunCommand({ ...pending, confirmed: true });
  },

  async rerunStream(run: StreamRun): Promise<void> {
    await hubActions.requestRunCommand({
      widget_id: run.widget_id,
      label: run.label,
      command: run.command,
      cwd: run.cwd,
      destructive: false,
    });
  },

  async toggleWorkerPool(enabled: boolean): Promise<WorkerPoolSnapshot> {
    const pool = await toggleWorker({ enabled });
    const normalized = normalizeWorkerPool(pool);
    setStore((prev) => ({ ...prev, workerPool: normalized }));
    return normalized;
  },

  async toggleSingleWorker(
    id: string,
    enabled: boolean,
  ): Promise<WorkerPoolSnapshot> {
    const pool = await toggleWorker({ id, enabled });
    const normalized = normalizeWorkerPool(pool);
    setStore((prev) => ({ ...prev, workerPool: normalized }));
    return normalized;
  },

  async resetStandbyWorker(id: string): Promise<WorkerView> {
    const updated = await resetWorker(id);
    setStore((prev) => ({
      ...prev,
      workerPool: {
        ...prev.workerPool,
        workers: upsertWorkerView(prev.workerPool.workers, updated),
      },
    }));
    return updated;
  },

  async dispatchStandbyWorker(
    req: DispatchWorkerRequest,
  ): Promise<DispatchWorkerResponse> {
    const res = await dispatchWorker(req);
    if (res.stream_run_id) {
      setStore((prev) => ({
        ...prev,
        activeStreamId: res.stream_run_id ?? prev.activeStreamId,
        streamDrawerOpen: true,
      }));
    }
    return res;
  },

  async removeStandbyWorker(id: string): Promise<boolean> {
    const removed = await removeWorker(id);
    const pool = await listWorkers(true);
    setStore((prev) => ({
      ...prev,
      workerPool: normalizeWorkerPool(pool),
    }));
    return removed;
  },

  async rerunWorkerVerify(
    workerId: string,
    req?: RerunVerifyRequest,
  ): Promise<WorkerJob> {
    const job = await rerunWorkerVerify(workerId, req);
    const streamId = job.verify_stream_id ?? job.stream_run_id;
    setStore((prev) => ({
      ...prev,
      workerPool: {
        ...prev.workerPool,
        jobs: upsertWorkerJob(prev.workerPool.jobs, job),
      },
      ...(streamId
        ? {
            activeStreamId: streamId,
            streamDrawerOpen: true,
          }
        : {}),
    }));
    return job;
  },

  viewWorkerDiff(
    path: string,
    workerId?: string,
    worktreePath?: string | null,
  ): void {
    hubActions.jumpToLocation({
      path,
      start_line: 1,
      end_line: 1,
      agent_id: workerId,
      worktree_path: worktreePath ?? undefined,
    });
  },

  setActiveHubTab(tab: HubTab) {
    setStore((prev) =>
      prev.activeHubTab === tab ? prev : { ...prev, activeHubTab: tab },
    );
  },

  setAskContext(context: QaContext | null) {
    setStore((prev) => ({ ...prev, askContext: context }));
  },

  openQuickAsk(context?: QaContext | null) {
    setStore((prev) => ({
      ...prev,
      askContext: context ?? null,
      activeHubTab: "ask",
      askFocusNonce: prev.askFocusNonce + 1,
    }));
  },

  async ask(req: AskRequest): Promise<QaEntry> {
    const entry = await apiAskQuestion(req);
    setStore((prev) => ({
      ...prev,
      qaHistory: upsertQaEntry(prev.qaHistory, entry),
    }));
    return entry;
  },

  async pinQa(id: string, pinned: boolean): Promise<QaEntry> {
    const updated = await apiPinQaEntry(id, pinned);
    setStore((prev) => ({
      ...prev,
      qaHistory: upsertQaEntry(prev.qaHistory, updated),
    }));
    return updated;
  },

  async deleteQa(id: string): Promise<boolean> {
    const removed = await apiDeleteQaEntry(id);
    if (removed) {
      setStore((prev) => ({
        ...prev,
        qaHistory: prev.qaHistory.filter((q) => q.id !== id),
      }));
    }
    return removed;
  },

  async releaseLease(leaseId: string): Promise<boolean> {
    const removed = await apiReleaseLease(leaseId);
    if (removed) {
      setStore((prev) => ({
        ...prev,
        leases: prev.leases.filter((l) => l.lease_id !== leaseId),
      }));
    }
    return removed;
  },

  async approveTidyPlan(planId: string, approved: boolean): Promise<TidyPlan> {
    return apiApproveTidyPlan(planId, approved);
  },

  async toggleProactive(enabled: boolean): Promise<ProactiveStatus> {
    const status = await apiToggleProactive(enabled);
    setStore((prev) => ({ ...prev, proactiveStatus: status }));
    return status;
  },

  async snoozeProactive(minutes: number): Promise<ProactiveStatus> {
    const status = await apiSnoozeProactive(minutes);
    setStore((prev) => ({ ...prev, proactiveStatus: status }));
    return status;
  },

  async muteProactiveTrigger(
    triggerId: ProactiveTriggerId,
    muted: boolean,
  ): Promise<ProactiveStatus> {
    const status = await apiMuteProactiveTrigger(triggerId, muted);
    setStore((prev) => ({ ...prev, proactiveStatus: status }));
    return status;
  },

  async switchProject(projectId: string): Promise<HubStateSnapshot> {
    const snap = await apiSwitchProject(projectId);
    applySnapshot(snap);
    if (snap.active_location) {
      await loadActiveFile(
        snap.active_location.path,
        snap.active_location.agent_id,
        snap.active_location.worktree_path ?? undefined,
      );
    } else {
      setStore((prev) => ({ ...prev, activeFile: null }));
    }
    return snap;
  },

  async switchWorkspace(workspaceRoot: string): Promise<HubStateSnapshot> {
    const snap = await apiSwitchWorkspace(workspaceRoot);
    applySnapshot(snap);
    if (snap.active_location) {
      await loadActiveFile(
        snap.active_location.path,
        snap.active_location.agent_id,
        snap.active_location.worktree_path ?? undefined,
      );
    } else {
      setStore((prev) => ({ ...prev, activeFile: null }));
    }
    return snap;
  },

  async updateWorkspaceConfig(
    config: PineburstConfig,
  ): Promise<PineburstConfig> {
    const saved = await apiUpdateConfig(config);
    setStore((prev) => {
      const nextProactiveEnabled = saved.proactive?.enabled;
      const nextProactiveStatus =
        prev.proactiveStatus && nextProactiveEnabled !== undefined
          ? { ...prev.proactiveStatus, enabled: nextProactiveEnabled }
          : prev.proactiveStatus;
      return {
        ...prev,
        config: saved,
        proactiveStatus: nextProactiveStatus,
      };
    });
    return saved;
  },

  async pinProject(
    id: string,
    pinned: boolean,
  ): Promise<ProjectRegistrySnapshot> {
    const registry = await apiPinProject(id, pinned);
    setStore((prev) => ({ ...prev, projectRegistry: registry }));
    return registry;
  },

  async hideProject(
    id: string,
    hidden: boolean,
  ): Promise<ProjectRegistrySnapshot> {
    const registry = await apiHideProject(id, hidden);
    setStore((prev) => ({ ...prev, projectRegistry: registry }));
    return registry;
  },

  setUiMode(mode: UiMode) {
    if (typeof window !== "undefined") {
      try {
        window.localStorage.setItem(UI_MODE_STORAGE_KEY, mode);
      } catch {
        // ignore
      }
    }
    setStore((prev) => ({
      ...prev,
      uiMode: mode,
      centerMode: mode === "clean" && prev.centerMode !== "code" ? "code" : prev.centerMode,
    }));
  },

  toggleUiMode() {
    hubActions.setUiMode(storeState.uiMode === "clean" ? "workbench" : "clean");
  },

  async fetchDecisionCard(req: DecisionCardRequest): Promise<DecisionSummary> {
    return apiGetDecisionCard(req);
  },

  async startOrchestrationRun(req: OrchestrationRunRequest): Promise<OrchestrationRun> {
    const run = await apiStartOrchestrationRun(req);
    setStore((prev) => ({
      ...prev,
      orchestrationRuns: upsertOrchestrationRun(prev.orchestrationRuns, run),
    }));
    return run;
  },

  async orchestrationAction(
    runId: string,
    action: OrchestrationAction,
    note?: string,
  ): Promise<OrchestrationRun> {
    const run = await apiOrchestrationAction(runId, { action, note: note ?? null });
    setStore((prev) => ({
      ...prev,
      orchestrationRuns: upsertOrchestrationRun(prev.orchestrationRuns, run),
    }));
    return run;
  },

  async dispatchRace(req: RaceDispatchRequest): Promise<RaceSession> {
    setStore((prev) => ({ ...prev, burstCollapsed: false }));
    const session = await apiDispatchRace(req);
    setStore((prev) => {
      const idx = prev.races.findIndex((r) => r.race_id === session.race_id);
      const races =
        idx >= 0
          ? prev.races.map((r, i) => (i === idx ? session : r))
          : [session, ...prev.races];
      return { ...prev, races };
    });
    return session;
  },

  async selectRaceWinner(
    raceId: string,
    req: RaceSelectWinnerRequest,
  ): Promise<RaceSession> {
    const session = await apiSelectRaceWinner(raceId, req);
    setStore((prev) => ({
      ...prev,
      races: prev.races.map((r) => (r.race_id === session.race_id ? session : r)),
    }));
    return session;
  },

  async runAdversarialVerify(
    req: AdversarialVerifyRequest,
  ): Promise<AdversarialGateResult> {
    return apiRunAdversarialVerify(req);
  },

  async compileTaste(minOccurrences?: number): Promise<TasteCompileReport> {
    const report = await apiCompileTasteRules(minOccurrences);
    setStore((prev) => ({ ...prev, tasteRules: report.all_rules }));
    return report;
  },

  async decideTasteRule(
    id: string,
    req: TasteRuleDecisionRequest,
  ): Promise<TasteRule> {
    const updated = await apiDecideTasteRule(id, req);
    setStore((prev) => ({
      ...prev,
      tasteRules: prev.tasteRules.map((r) => (r.id === updated.id ? updated : r)),
    }));
    return updated;
  },

  async recordTasteSignal(req: RecordTasteSignalRequest): Promise<void> {
    await apiRecordTasteSignal(req);
  },

  async discardSpeculative(id: string): Promise<boolean> {
    const ok = await apiDiscardSpeculativeItem(id);
    if (ok) {
      setStore((prev) => ({
        ...prev,
        speculativeInbox: prev.speculativeInbox.filter((i) => i.id !== id),
      }));
    }
    return ok;
  },
};

export function useHubStoreSnapshot(): HubStoreState {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => storeState,
  );

}

export function useHubStore(): HubStoreState {
  const state = useHubStoreSnapshot();

  useEffect(() => {
    let active = true;

    void getSnapshot()
      .then((snap) => {
        if (!active) return;
        applySnapshot(snap);
        if (snap.active_location) {
          void loadActiveFile(
            snap.active_location.path,
            snap.active_location.agent_id,
            snap.active_location.worktree_path ?? undefined,
          );
        }
      })
      .catch((err: unknown) => {
        if (!active) return;
        setStore((prev) => ({
          ...prev,
          connected: false,
          error: err instanceof Error ? err.message : String(err),
        }));
      });

    const unsubscribe = subscribeEvents((ev) => {
      if (active) {
        applyEvent(ev);
      }
    });

    return () => {
      active = false;
      unsubscribe();
    };
  }, []);

  return state;
}

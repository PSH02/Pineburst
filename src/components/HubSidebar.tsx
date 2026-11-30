import { useEffect, useMemo, useRef, useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  Compass,
  Cpu,
  Eye,
  GitBranch,
  Lock,
  MessageCircleQuestion,
  MessageSquare,
  Pin,
  Plus,
  Radio,
  RotateCcw,
  ShieldCheck,
  SlidersHorizontal,
  Unlock,
  Users,
} from "lucide-react";
import { useTranslation } from "../i18n";
import {
  hubActions,
  type HubFollowMode,
  type HubTab,
  type JumpToLocationParams,
} from "../store/useHubStore";
import type {
  AgentSession,
  AskRequest,
  BoardMessage,
  BoardPostRequest,
  CodeLocation,
  DispatchWorkerRequest,
  LeaseMode,
  LineDiff,
  ProactiveStatus,
  ProactiveTriggerId,
  QaContext,
  QaEntry,
  RerunVerifyRequest,
  ResourceLease,
  TrajectoryEvent,
  TrajectoryKind,
  WorkerPoolSnapshot,
  WorkerStatus,
  WorkerTier,
} from "../types/pineburst";
import { AskPanel } from "./AskPanel";
import { BoardFeed } from "./BoardFeed";
import { OrchestrationTimeline } from "./OrchestrationTimeline";
import {
  FruitAvatar,
  PineappleMascot,
  statusToFruitExpression,
} from "./FruitIcons";

interface HubSidebarProps {
  workspaceRoot?: string;
  agents: AgentSession[];
  selectedAgentId: string | null;
  followMode: HubFollowMode;
  history: CodeLocation[];
  activeLocation: CodeLocation | null;
  board?: BoardMessage[];
  focusedJobId?: string | null;
  onFocusJob?: (jobId: string) => void;
  onOpenStream?: (runId: string) => void;
  trajectory?: TrajectoryEvent[];
  worktreeDiffs?: Record<string, Record<string, LineDiff[]>>;
  activeFilePath?: string | null;
  workerPool?: WorkerPoolSnapshot;
  activeTab?: HubTab;
  leases?: ResourceLease[];
  gatekeeperEnabled?: boolean;
  hooksEnabled?: boolean;
  proactiveEnabled?: boolean;
  pulsesCount?: number;
  proactiveStatus?: ProactiveStatus | null;
  activePlaybook?: string | null;
  qaHistory?: QaEntry[];
  askContext?: QaContext | null;
  askFocusNonce?: number;
  onTabChange?: (tab: HubTab) => void;
  onSelectLocation?: (location: CodeLocation) => void;
  onJumpToLocation?: (params: JumpToLocationParams) => void;
  onPostBoard?: (req: BoardPostRequest) => Promise<unknown> | void;
  onOpenWorkerSettings?: (workerId: string | null) => void;
  onResetWorker?: (id: string) => Promise<unknown> | void;
  onRetryWithWorker?: (
    workerId: string,
    task: string,
    relatedPath?: string | null,
  ) => Promise<unknown> | void;
  onRerunVerify?: (
    workerId: string,
    req?: RerunVerifyRequest,
  ) => Promise<unknown> | void;
  onViewDiff?: (
    path: string,
    workerId?: string,
    worktreePath?: string | null,
  ) => void;
  onReleaseLease?: (leaseId: string) => Promise<unknown> | void;
  onApproveTidyPlan?: (
    planId: string,
    approved: boolean,
  ) => Promise<unknown> | void;
  onMuteProactiveTrigger?: (
    triggerId: ProactiveTriggerId,
    muted: boolean,
  ) => Promise<unknown> | void;
  onDispatchWorker?: (req: DispatchWorkerRequest) => Promise<unknown> | void;
  onAsk?: (req: AskRequest) => Promise<QaEntry>;
  onPinQa?: (id: string, pinned: boolean) => Promise<unknown> | void;
  onDeleteQa?: (id: string) => Promise<unknown> | void;
  onClearAskContext?: () => void;
}

function formatRelativeTime(isoTimestamp: string, nowMs: number): string {
  const parsed = Date.parse(isoTimestamp);
  if (Number.isNaN(parsed)) return "";
  const diffSec = Math.max(0, Math.floor((nowMs - parsed) / 1000));
  if (diffSec < 10) return "just now";
  if (diffSec < 60) return `${diffSec}s ago`;
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `${diffMin}m ago`;
  const diffHr = Math.floor(diffMin / 60);
  if (diffHr < 24) return `${diffHr}h ago`;
  return `${Math.floor(diffHr / 24)}d ago`;
}

function formatRemainingTtl(expiresAt: string, nowMs: number): string {
  const parsed = Date.parse(expiresAt);
  if (Number.isNaN(parsed)) return "";
  const remainingSec = Math.max(0, Math.ceil((parsed - nowMs) / 1000));
  if (remainingSec < 60) return `${remainingSec}s`;
  const mins = Math.floor(remainingSec / 60);
  const secs = remainingSec % 60;
  return secs > 0 ? `${mins}m ${secs}s` : `${mins}m`;
}

function formatShortTime(isoTimestamp: string): string {
  const d = new Date(isoTimestamp);
  if (Number.isNaN(d.getTime())) return "";
  return d.toLocaleTimeString([], {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}

function basename(filePath: string): string {
  const parts = filePath.split(/[\\/]/);
  return parts[parts.length - 1] || filePath;
}

function StatusDot({
  status,
  t,
}: {
  status: AgentSession["status"];
  t: ReturnType<typeof useTranslation>["t"];
}) {
  if (status === "reading") {
    return (
      <span className="inline-flex shrink-0 items-center gap-1.5 text-[11px] font-medium text-[var(--pb-text-muted)]">
        <span className="pine-pulse-dot h-1.5 w-1.5 rounded-full bg-sky-500 dark:bg-sky-400" />
        {t("hub.statusReading")}
      </span>
    );
  }
  if (status === "editing") {
    return (
      <span className="inline-flex shrink-0 items-center gap-1.5 text-[11px] font-medium text-[var(--pb-text-muted)]">
        <span className="pine-pulse-dot h-1.5 w-1.5 rounded-full bg-[var(--pb-warning)]" />
        {t("hub.statusEditing")}
      </span>
    );
  }
  return (
    <span className="inline-flex shrink-0 items-center gap-1.5 text-[11px] text-[var(--pb-text-faint)]">
      <span className="h-1.5 w-1.5 rounded-full bg-[var(--pb-text-faint)] opacity-55" />
      {t("hub.statusIdle")}
    </span>
  );
}

function trajectoryNodeDotClass(kind: TrajectoryKind): string {
  if (kind === "edit") return "bg-[var(--pb-warning)]";
  if (kind === "open") return "bg-[var(--pb-accent)]";
  return "bg-sky-500 dark:bg-sky-400";
}

function TrajectoryKindLabel({ kind }: { kind: TrajectoryKind }) {
  if (kind === "edit") {
    return (
      <span className="shrink-0 font-mono text-[10px] font-medium text-[var(--pb-warning)]">
        Edit
      </span>
    );
  }
  if (kind === "open") {
    return (
      <span className="shrink-0 font-mono text-[10px] font-medium text-[var(--pb-accent)]">
        Open
      </span>
    );
  }
  return (
    <span className="shrink-0 font-mono text-[10px] font-medium text-sky-600 dark:text-sky-400">
      Read
    </span>
  );
}

function WorkerTierBadge({
  tier,
  t,
}: {
  tier?: WorkerTier;
  t: ReturnType<typeof useTranslation>["t"];
}) {
  if (!tier) return null;
  if (tier === "heavy") {
    return (
      <span className="inline-flex shrink-0 items-center rounded border border-violet-500/25 bg-violet-500/10 px-1.5 py-0.5 text-[10px] font-medium leading-none text-violet-700 dark:text-violet-300">
        {t("hub.tierHeavy")}
      </span>
    );
  }
  if (tier === "fast") {
    return (
      <span className="inline-flex shrink-0 items-center rounded border border-[var(--pb-accent)]/25 bg-[var(--pb-accent-soft)] px-1.5 py-0.5 text-[10px] font-medium leading-none text-[var(--pb-accent)]">
        {t("hub.tierFast")}
      </span>
    );
  }
  return (
    <span className="inline-flex shrink-0 items-center rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 text-[10px] font-medium leading-none text-[var(--pb-text-muted)]">
      {t("hub.tierStandard")}
    </span>
  );
}

function WorkerStatusBadge({
  status,
  lastError,
  t,
}: {
  status: WorkerStatus;
  lastError?: string | null;
  t: ReturnType<typeof useTranslation>["t"];
}) {
  if (status === "running") {
    return (
      <span className="inline-flex shrink-0 items-center gap-1.5 text-[10.5px] font-medium text-[var(--pb-text-muted)]">
        <span className="pine-pulse-dot h-1.5 w-1.5 rounded-full bg-sky-500 dark:bg-sky-400" />
        {t("hub.statusRunning")}
      </span>
    );
  }
  if (status === "verifying") {
    return (
      <span className="inline-flex shrink-0 items-center gap-1 text-[10.5px] font-medium text-[var(--pb-accent)]">
        <span className="pine-pulse-dot h-1.5 w-1.5 rounded-full bg-[var(--pb-accent)]" />
        <ShieldCheck className="h-3 w-3 shrink-0" />
        {t("hub.statusVerifying")}
      </span>
    );
  }
  if (status === "exhausted") {
    return (
      <span
        className="inline-flex shrink-0 items-center gap-1.5 text-[10.5px] font-medium text-[var(--pb-danger)]"
        title={lastError ?? t("hub.statusExhausted")}
      >
        <span className="h-1.5 w-1.5 rounded-full bg-[var(--pb-danger)]" />
        {t("hub.statusExhausted")}
      </span>
    );
  }
  if (status === "disabled") {
    return (
      <span className="inline-flex shrink-0 items-center gap-1.5 text-[10.5px] text-[var(--pb-text-faint)]">
        <span className="h-1.5 w-1.5 rounded-full bg-[var(--pb-text-faint)] opacity-55" />
        {t("hub.statusDisabled")}
      </span>
    );
  }
  return (
    <span className="inline-flex shrink-0 items-center gap-1.5 text-[10.5px] text-[var(--pb-text-muted)]">
      <span className="h-1.5 w-1.5 rounded-full bg-[var(--pb-accent)] opacity-85" />
      {t("hub.statusStandby")}
    </span>
  );
}

function leaseModeLabel(
  mode: LeaseMode,
  t: ReturnType<typeof useTranslation>["t"],
): string {
  switch (mode) {
    case "read":
      return t("gatekeeper.leaseModeRead");
    case "write":
      return t("gatekeeper.leaseModeWrite");
    case "exclusive":
      return t("gatekeeper.leaseModeExclusive");
  }
}

function ToggleSwitch({
  checked,
  onToggle,
  label,
  size = "sm",
}: {
  checked: boolean;
  onToggle: () => void;
  label: string;
  size?: "sm" | "xs";
}) {
  const trackSize = size === "xs" ? "h-3.5 w-6" : "h-4 w-7";
  const thumbSize = size === "xs" ? "h-2.5 w-2.5" : "h-3 w-3";
  const translateOn = size === "xs" ? "translate-x-2.5" : "translate-x-3";

  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      title={label}
      onClick={(e) => {
        e.stopPropagation();
        onToggle();
      }}
      className={`relative inline-flex shrink-0 cursor-pointer items-center rounded-full p-0.5 transition-colors focus:outline-none focus-visible:ring-1 focus-visible:ring-[var(--pb-border-strong)] ${trackSize} ${
        checked ? "bg-[var(--pb-accent)]" : "bg-[var(--pb-border-strong)]"
      }`}
    >
      <span
        className={`pointer-events-none inline-block rounded-full bg-[var(--pb-elevated)] shadow-[var(--pb-shadow-sm)] transition-transform ${thumbSize} ${
          checked ? translateOn : "translate-x-0"
        }`}
      />
    </button>
  );
}

export function HubSidebar({
  workspaceRoot,
  agents,
  selectedAgentId,
  followMode,
  history,
  activeLocation,
  board = [],
  focusedJobId,
  onFocusJob,
  onOpenStream,
  trajectory = [],
  worktreeDiffs = {},
  activeFilePath = null,
  workerPool = { enabled: true, workers: [], jobs: [] },
  activeTab: controlledTab,
  leases = [],
  gatekeeperEnabled = false,
  hooksEnabled = false,
  proactiveEnabled = false,
  pulsesCount = 0,
  proactiveStatus = null,
  activePlaybook = null,
  qaHistory = [],
  askContext = null,
  askFocusNonce = 0,
  onTabChange,
  onSelectLocation = hubActions.selectLocation,
  onJumpToLocation = hubActions.jumpToLocation,
  onPostBoard = hubActions.postBoard,
  onOpenWorkerSettings,
  onResetWorker = hubActions.resetStandbyWorker,
  onRetryWithWorker = (workerId, task, relatedPath) =>
    hubActions.dispatchStandbyWorker({
      worker_id: workerId,
      task,
      related_path: relatedPath ?? null,
      wait_for_result: false,
      requested_by: "user",
    }),
  onRerunVerify = hubActions.rerunWorkerVerify,
  onViewDiff = hubActions.viewWorkerDiff,
  onReleaseLease = hubActions.releaseLease,
  onApproveTidyPlan = hubActions.approveTidyPlan,
  onMuteProactiveTrigger = hubActions.muteProactiveTrigger,
  onDispatchWorker = hubActions.dispatchStandbyWorker,
  onAsk = hubActions.ask,
  onPinQa = hubActions.pinQa,
  onDeleteQa = hubActions.deleteQa,
  onClearAskContext = () => hubActions.setAskContext(null),
}: HubSidebarProps) {
  const { t } = useTranslation();
  const [width, setWidth] = useState(284);
  const [localTab, setLocalTab] = useState<HubTab>("agents");
  const activeTab = controlledTab ?? localTab;
  const setActiveTab = (next: HubTab) => {
    if (onTabChange) {
      onTabChange(next);
    } else {
      setLocalTab(next);
    }
  };

  const [seenBoardId, setSeenBoardId] = useState<number>(0);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [releasingLeaseId, setReleasingLeaseId] = useState<string | null>(null);
  const [trajectoryOpenOverride, setTrajectoryOpenOverride] = useState<
    boolean | null
  >(null);
  const [allAgentsView, setAllAgentsView] = useState<
    "auto" | "files" | "trajectory"
  >("auto");
  const resizingRef = useRef<{ startX: number; startWidth: number } | null>(
    null,
  );

  const hasPulseEvents = trajectory.length > 0 || pulsesCount > 0;
  const trajectoryCollapsed =
    trajectoryOpenOverride !== null
      ? !trajectoryOpenOverride
      : !hooksEnabled && !hasPulseEvents;

  useEffect(() => {
    const intervalMs = leases.length > 0 ? 1_000 : 15_000;
    const id = window.setInterval(() => setNowMs(Date.now()), intervalMs);
    return () => window.clearInterval(id);
  }, [leases.length]);

  useEffect(() => {
    const handleMouseMove = (e: MouseEvent) => {
      if (!resizingRef.current) return;
      const delta = e.clientX - resizingRef.current.startX;
      const next = Math.min(
        400,
        Math.max(236, resizingRef.current.startWidth + delta),
      );
      setWidth(next);
    };
    const handleMouseUp = () => {
      resizingRef.current = null;
    };
    window.addEventListener("mousemove", handleMouseMove);
    window.addEventListener("mouseup", handleMouseUp);
    return () => {
      window.removeEventListener("mousemove", handleMouseMove);
      window.removeEventListener("mouseup", handleMouseUp);
    };
  }, []);

  const latestBoardId = board[board.length - 1]?.id ?? 0;

  useEffect(() => {
    setSeenBoardId(0);
  }, [workspaceRoot]);

  useEffect(() => {
    if (activeTab === "board" && latestBoardId > seenBoardId) {
      setSeenBoardId(latestBoardId);
    }
  }, [activeTab, latestBoardId, seenBoardId]);

  const unreadBoardCount = useMemo(() => {
    if (activeTab === "board") return 0;
    return board.filter((m) => m.id > seenBoardId).length;
  }, [activeTab, board, seenBoardId]);

  const agentById = useMemo(() => {
    const map = new Map<string, AgentSession>();
    for (const agent of agents) {
      map.set(agent.id, agent);
    }
    return map;
  }, [agents]);

  const selectedAgent = selectedAgentId
    ? (agentById.get(selectedAgentId) ?? null)
    : null;

  const selectedAgentTrajectory = useMemo(() => {
    if (!selectedAgentId) return [];
    return trajectory.filter((ev) => ev.agent_id === selectedAgentId);
  }, [trajectory, selectedAgentId]);

  const activeAgentCount = agents.filter((a) => a.status !== "idle").length;

  const handleOpenRelatedPath = (path: string, agentId?: string) => {
    const matchedAgent = agentId ? agentById.get(agentId) : undefined;
    onJumpToLocation({
      path,
      start_line: 1,
      end_line: 1,
      agent_id: agentId,
      worktree_path: matchedAgent?.worktree_path ?? undefined,
      branch_name: matchedAgent?.branch_name ?? undefined,
    });
  };

  return (
    <aside
      style={{ width }}
      className="relative flex h-full shrink-0 flex-col border-r border-[var(--pb-border)] bg-[var(--pb-surface)] select-none"
    >
      {/* Hub Header + Playbook Micro-Badge + Follow/Pin Segmented Toggle */}
      <div className="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-[var(--pb-border)] px-3">
        <div className="flex min-w-0 items-center gap-1.5">
          <span className="text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--pb-text-muted)]">
            {t("hub.title")}
          </span>
          {activePlaybook && (
            <span
              title={`Active playbook: ${activePlaybook}`}
              className="inline-flex max-w-[96px] items-center gap-1 truncate rounded-full border border-[var(--pb-accent)]/25 bg-[var(--pb-accent-soft)] px-1.5 py-0.5 font-mono text-[9.5px] font-medium text-[var(--pb-accent)]"
            >
              <Compass className="h-2.5 w-2.5 shrink-0" />
              <span className="truncate">{activePlaybook}</span>
            </span>
          )}
        </div>

        <div
          className="inline-flex shrink-0 items-center rounded-lg bg-[var(--pb-subtle)] p-0.5 text-[11px]"
          role="group"
          aria-label="Tracking Mode"
        >
          <button
            type="button"
            onClick={() => hubActions.setFollowMode("follow")}
            title={t("hub.follow")}
            className={`inline-flex items-center gap-1 rounded-md px-2 py-0.5 font-medium transition-colors ${
              followMode === "follow"
                ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
            }`}
          >
            <Radio
              className={`h-3 w-3 ${
                followMode === "follow" ? "text-[var(--pb-accent)]" : ""
              }`}
            />
            {t("hub.follow")}
          </button>
          <button
            type="button"
            onClick={() => hubActions.setFollowMode("pin")}
            title={t("hub.pin")}
            className={`inline-flex items-center gap-1 rounded-md px-2 py-0.5 font-medium transition-colors ${
              followMode === "pin"
                ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
            }`}
          >
            <Pin
              className={`h-3 w-3 ${
                followMode === "pin" ? "text-[var(--pb-warning)]" : ""
              }`}
            />
            {t("hub.pin")}
          </button>
        </div>
      </div>

      {/* Agents | Board | Ask 3-Way Segmented Tabs */}
      <div className="border-b border-[var(--pb-border)] px-2.5 py-2">
        <div
          className="grid grid-cols-3 gap-0.5 rounded-xl bg-[var(--pb-subtle)] p-0.5 text-[11px]"
          role="tablist"
          aria-label="Hub Sections"
        >
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === "agents"}
            onClick={() => setActiveTab("agents")}
            className={`flex items-center justify-center gap-1 rounded-lg px-1.5 py-1 font-medium transition-colors ${
              activeTab === "agents"
                ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
            }`}
          >
            <Users className="h-3 w-3 shrink-0 text-[var(--pb-text-muted)]" />
            <span className="truncate">Agents</span>
            <span className="font-mono text-[10px] tabular-nums text-[var(--pb-text-faint)]">
              {agents.length}
            </span>
          </button>

          <button
            type="button"
            role="tab"
            aria-selected={activeTab === "board"}
            onClick={() => {
              setActiveTab("board");
              setSeenBoardId(latestBoardId);
            }}
            className={`flex items-center justify-center gap-1 rounded-lg px-1.5 py-1 font-medium transition-colors ${
              activeTab === "board"
                ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
            }`}
          >
            <MessageSquare className="h-3 w-3 shrink-0 text-[var(--pb-text-muted)]" />
            <span className="truncate">{t("board.title")}</span>
            <span className="font-mono text-[10px] tabular-nums text-[var(--pb-text-faint)]">
              {board.length}
            </span>
            {unreadBoardCount > 0 && (
              <span
                className="h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--pb-accent)]"
                title={`${unreadBoardCount} unread message(s)`}
              />
            )}
          </button>

          <button
            type="button"
            role="tab"
            aria-selected={activeTab === "ask"}
            onClick={() => setActiveTab("ask")}
            className={`flex items-center justify-center gap-1 rounded-lg px-1.5 py-1 font-medium transition-colors ${
              activeTab === "ask"
                ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
            }`}
          >
            <MessageCircleQuestion className="h-3 w-3 shrink-0 text-[var(--pb-text-muted)]" />
            <span className="truncate">{t("ask.title")}</span>
            {qaHistory.length > 0 && (
              <span className="font-mono text-[10px] tabular-nums text-[var(--pb-text-faint)]">
                {qaHistory.length}
              </span>
            )}
          </button>
        </div>
      </div>

      {activeTab === "board" && <OrchestrationTimeline />}
      {activeTab === "board" ? (
        <BoardFeed
          messages={board}
          focusedJobId={focusedJobId}
          onFocusJob={onFocusJob}
          onOpenStream={onOpenStream}
          agents={agents}
          workers={workerPool.workers}
          proactiveStatus={proactiveStatus}
          proactiveEnabled={proactiveEnabled}
          activeFilePath={activeFilePath}
          onPostBoard={onPostBoard}
          onOpenRelatedPath={handleOpenRelatedPath}
          onResetWorker={onResetWorker}
          onRetryWithWorker={onRetryWithWorker}
          onRerunVerify={onRerunVerify}
          onViewDiff={onViewDiff}
          onApproveTidyPlan={onApproveTidyPlan}
          onMuteProactiveTrigger={onMuteProactiveTrigger}
          onDispatchWorker={onDispatchWorker}
        />
      ) : activeTab === "ask" ? (
        <AskPanel
          qaHistory={qaHistory}
          workers={workerPool.workers}
          askContext={askContext}
          askFocusNonce={askFocusNonce}
          onClearContext={onClearAskContext}
          onAsk={onAsk}
          onPinQa={onPinQa}
          onDeleteQa={onDeleteQa}
          onJumpToLocation={onJumpToLocation}
        />
      ) : (
        <>
          {/* 1) Active Agents Section */}
          <div className="max-h-[34%] space-y-0.5 overflow-y-auto border-b border-[var(--pb-border)] p-2">
            <div className="flex items-center justify-between px-1.5 pb-1">
              <span className="text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--pb-text-muted)]">
                {t("hub.activeAgents")}
              </span>
              <span className="font-mono text-[10.5px] tabular-nums text-[var(--pb-text-faint)]">
                {agents.length}
              </span>
            </div>

            <button
              type="button"
              onClick={() => hubActions.setSelectedAgentId(null)}
              className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-xs transition-colors ${
                selectedAgentId === null
                  ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] ring-1 ring-[var(--pb-border-strong)] shadow-[var(--pb-shadow-sm)]"
                  : "text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
              }`}
            >
              <span className="flex items-center gap-2 font-medium">
                <Eye className="h-3.5 w-3.5 text-[var(--pb-text-muted)]" />
                All Agents
              </span>
              <span className="font-mono text-[10.5px] tabular-nums text-[var(--pb-text-faint)]">
                {activeAgentCount > 0
                  ? `${activeAgentCount} active`
                  : `${agents.length} total`}
              </span>
            </button>

            {agents.length === 0 ? (
              <div className="flex flex-col items-center px-2.5 py-4 text-center text-[11.5px] text-[var(--pb-text-faint)]">
                <PineappleMascot
                  expression="standby"
                  size={34}
                  className="mb-1.5"
                />
                <p>{t("hub.noActiveAgents")}</p>
                <p className="mt-0.5 text-[10.5px] opacity-80">
                  MCP /{" "}
                  <code className="rounded bg-[var(--pb-subtle)] px-1 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)]">
                    /pulse
                  </code>
                </p>
              </div>
            ) : (
              agents.map((agent) => {
                const isSelected = selectedAgentId === agent.id;
                const fileLabel = agent.active_file
                  ? `${basename(agent.active_file)}${
                      agent.active_line ? `:${agent.active_line}` : ""
                    }`
                  : "No active file";

                const worktreeDiffMap = agent.worktree_path
                  ? worktreeDiffs[agent.worktree_path]
                  : undefined;
                const modifiedFileCount = worktreeDiffMap
                  ? Object.values(worktreeDiffMap).filter((d) => d.length > 0)
                      .length
                  : 0;

                const branchLabel =
                  agent.branch_name ??
                  (agent.worktree_path ? basename(agent.worktree_path) : null);

                return (
                  <button
                    key={agent.id}
                    type="button"
                    onClick={() => hubActions.setSelectedAgentId(agent.id)}
                    className={`group flex w-full flex-col gap-1 rounded-lg px-2.5 py-2 text-left transition-colors ${
                      isSelected
                        ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] ring-1 ring-[var(--pb-border-strong)] shadow-[var(--pb-shadow-sm)]"
                        : "text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                    }`}
                  >
                    <div className="flex w-full items-center justify-between gap-2">
                      <span className="flex min-w-0 items-center gap-1.5">
                        <FruitAvatar
                          fruit={agent.avatar}
                          agentId={agent.id}
                          expression={statusToFruitExpression(agent.status)}
                          size={18}
                          className="shrink-0"
                        />
                        <span className="truncate text-[12.5px] font-medium text-[var(--pb-text)]">
                          {agent.name}
                        </span>
                        {agent.client_name && (
                          <span className="shrink-0 truncate text-[11px] text-[var(--pb-text-faint)]">
                            {agent.client_name}
                          </span>
                        )}
                      </span>
                      <StatusDot status={agent.status} t={t} />
                    </div>

                    <div
                      className="flex items-center justify-between gap-2 pl-[24px] text-[11px]"
                      title={
                        agent.worktree_path
                          ? `${agent.active_file ?? ""}\nWorktree: ${agent.worktree_path}${agent.branch_name ? ` (${agent.branch_name})` : ""}`
                          : (agent.active_file ?? undefined)
                      }
                    >
                      <span className="flex min-w-0 items-center gap-1 truncate text-[var(--pb-text-muted)]">
                        {branchLabel && (
                          <>
                            <span className="inline-flex min-w-0 items-center gap-1 truncate font-mono text-[10.5px]">
                              <GitBranch className="h-2.5 w-2.5 shrink-0 text-[var(--pb-text-faint)]" />
                              <span className="truncate">{branchLabel}</span>
                              {agent.is_worktree && (
                                <span className="shrink-0 font-sans text-[9.5px] font-medium text-[var(--pb-accent)]">
                                  wt
                                </span>
                              )}
                            </span>
                            <span className="shrink-0 text-[var(--pb-text-faint)]">
                              ·
                            </span>
                          </>
                        )}
                        <span className="truncate font-mono text-[10.5px] tabular-nums">
                          {fileLabel}
                        </span>
                      </span>

                      <span className="flex shrink-0 items-center gap-1.5 tabular-nums">
                        {modifiedFileCount > 0 && (
                          <span
                            className="font-mono text-[10.5px] text-[var(--pb-warning)]"
                            title={`${modifiedFileCount} modified file(s) in worktree`}
                          >
                            ~{modifiedFileCount}
                          </span>
                        )}
                        <span className="text-[10.5px] text-[var(--pb-text-faint)]">
                          {formatRelativeTime(agent.last_seen, nowMs)}
                        </span>
                      </span>
                    </div>
                  </button>
                );
              })
            )}
          </div>

          {/* 2) Standby Workers Section */}
          <div className="max-h-[30%] space-y-1 overflow-y-auto border-b border-[var(--pb-border)] p-2">
            <div className="flex items-center justify-between gap-2 px-1.5 pb-0.5">
              <div
                className="flex min-w-0 items-center gap-1.5"
                title={
                  workerPool.default_verify_cmd?.trim()
                    ? `${t("hub.defaultVerifyCmd")}: ${workerPool.default_verify_cmd.trim()}`
                    : undefined
                }
              >
                <span className="truncate text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--pb-text-muted)]">
                  {t("hub.standbyWorkers")}
                </span>
                <span className="font-mono text-[10.5px] tabular-nums text-[var(--pb-text-faint)]">
                  {workerPool.workers.length}
                </span>
              </div>

              <div className="flex shrink-0 items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => onOpenWorkerSettings?.(null)}
                  aria-label={t("hub.addWorker")}
                  title={t("hub.addWorker")}
                  className="inline-flex h-5 w-5 items-center justify-center rounded-md text-[var(--pb-text-muted)] transition-transform hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
                >
                  <Plus className="h-3.5 w-3.5" />
                </button>
                <ToggleSwitch
                  checked={workerPool.enabled}
                  onToggle={() =>
                    void hubActions.toggleWorkerPool(!workerPool.enabled)
                  }
                  label={t("hub.masterSwitch")}
                />
              </div>
            </div>

            {!workerPool.enabled && (
              <div className="mx-1 rounded-md bg-[var(--pb-subtle)] px-2 py-1 text-[10.5px] text-[var(--pb-text-faint)]">
                {t("hub.masterSwitch")}: {t("common.disabled")}
              </div>
            )}

            {workerPool.workers.length === 0 ? (
              <div className="px-2 py-2.5 text-center text-[11px] text-[var(--pb-text-faint)]">
                {t("hub.noStandbyWorkers")}{" "}
                <button
                  type="button"
                  onClick={() => onOpenWorkerSettings?.(null)}
                  className="font-medium text-[var(--pb-text-muted)] underline decoration-[var(--pb-border-strong)] underline-offset-2 transition-colors hover:text-[var(--pb-text)]"
                >
                  {t("hub.addWorker")}
                </button>
              </div>
            ) : (
              <div className="space-y-0.5">
                {workerPool.workers.map((worker) => {
                  const runnerBadge =
                    worker.runner.type === "cli" ? "CLI" : "API";
                  const ownVerifyCmd = worker.verify_cmd?.trim() || null;
                  const poolVerifyCmd =
                    workerPool.default_verify_cmd?.trim() || null;
                  const effectiveVerifyCmd = ownVerifyCmd ?? poolVerifyCmd;
                  const verifyHint = effectiveVerifyCmd
                    ? `\nVerify: ${effectiveVerifyCmd}${ownVerifyCmd ? "" : " (pool default)"}`
                    : "";
                  const rowActionTitle = `${
                    worker.last_stream_id
                      ? `Open last stream for ${worker.display_name}`
                      : `Configure ${worker.display_name}`
                  }${verifyHint}`;

                  return (
                    <div
                      key={worker.id}
                      role="button"
                      tabIndex={0}
                      title={rowActionTitle}
                      onClick={() => {
                        if (worker.last_stream_id) {
                          hubActions.setActiveStreamId(worker.last_stream_id);
                          hubActions.setStreamDrawerOpen(true);
                        } else {
                          onOpenWorkerSettings?.(worker.id);
                        }
                      }}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          if (worker.last_stream_id) {
                            hubActions.setActiveStreamId(worker.last_stream_id);
                            hubActions.setStreamDrawerOpen(true);
                          } else {
                            onOpenWorkerSettings?.(worker.id);
                          }
                        }
                      }}
                      className={`group flex w-full cursor-pointer flex-col gap-1 rounded-lg px-2 py-1.5 text-left transition-colors hover:bg-[var(--pb-hover)] ${
                        workerPool.enabled ? "" : "opacity-65"
                      }`}
                    >
                      <div className="flex items-center justify-between gap-1.5">
                        <div className="flex min-w-0 items-center gap-1.5">
                          <FruitAvatar
                            fruit={worker.fruit_icon ?? worker.avatar}
                            agentId={worker.id}
                            expression={statusToFruitExpression(worker.status)}
                            size={18}
                            className="shrink-0"
                          />
                          <span className="truncate text-[12px] font-medium text-[var(--pb-text)]">
                            {worker.display_name}
                          </span>
                          <span className="shrink-0 rounded bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] leading-none text-[var(--pb-text-muted)]">
                            {runnerBadge}
                          </span>
                          <WorkerTierBadge tier={worker.tier} t={t} />
                        </div>

                        <div className="flex shrink-0 items-center gap-1">
                          {worker.status === "exhausted" && (
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation();
                                void hubActions.resetStandbyWorker(worker.id);
                              }}
                              title={t("hub.resetWorker")}
                              className="inline-flex items-center gap-1 rounded border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--pb-text)] transition-transform hover:bg-[var(--pb-hover)] active:scale-95"
                            >
                              <RotateCcw className="h-2.5 w-2.5 text-[var(--pb-warning)]" />
                              <span>{t("hub.resetWorker")}</span>
                            </button>
                          )}

                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              onOpenWorkerSettings?.(worker.id);
                            }}
                            aria-label={`${t("hub.editWorker")} ${worker.display_name}`}
                            title={t("hub.editWorker")}
                            className="inline-flex h-5 w-5 items-center justify-center rounded text-[var(--pb-text-faint)] transition-colors hover:bg-[var(--pb-subtle)] hover:text-[var(--pb-text)]"
                          >
                            <SlidersHorizontal className="h-3 w-3" />
                          </button>

                          <ToggleSwitch
                            size="xs"
                            checked={worker.enabled}
                            onToggle={() =>
                              void hubActions.toggleSingleWorker(
                                worker.id,
                                !worker.enabled,
                              )
                            }
                            label={
                              worker.enabled
                                ? `Disable ${worker.display_name}`
                                : `Enable ${worker.display_name}`
                            }
                          />
                        </div>
                      </div>

                      <div className="flex items-center justify-between gap-2 pl-[24px]">
                        <span className="truncate text-[10.5px] text-[var(--pb-text-muted)]">
                          {worker.role || worker.id}
                        </span>
                        <WorkerStatusBadge
                          status={worker.status}
                          lastError={worker.last_error}
                          t={t}
                        />
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>

          {/* 3) Active Leases Mini Section (shown when gatekeeper enabled and leases exist) */}
          {gatekeeperEnabled && leases.length > 0 && (
            <div className="max-h-[22%] space-y-1 overflow-y-auto border-b border-[var(--pb-border)] p-2">
              <div className="flex items-center justify-between px-1.5 pb-0.5">
                <span className="inline-flex items-center gap-1 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--pb-text-muted)]">
                  <Lock className="h-3 w-3 text-[var(--pb-warning)]" />
                  <span>{t("gatekeeper.activeLeases")}</span>
                </span>
                <span className="font-mono text-[10.5px] tabular-nums text-[var(--pb-text-faint)]">
                  {leases.length}
                </span>
              </div>

              <div className="space-y-1">
                {leases.map((lease) => {
                  const ttl = formatRemainingTtl(lease.expires_at, nowMs);
                  const isReleasing = releasingLeaseId === lease.lease_id;
                  return (
                    <div
                      key={lease.lease_id}
                      className="flex flex-col gap-1 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-elevated)]/70 px-2 py-1.5"
                    >
                      <div className="flex items-center justify-between gap-1.5">
                        <span
                          className="min-w-0 truncate font-mono text-[10.5px] font-medium text-[var(--pb-text)]"
                          title={lease.resource}
                        >
                          {lease.resource}
                        </span>
                        <div className="flex shrink-0 items-center gap-1">
                          {ttl && (
                            <span className="font-mono text-[10px] tabular-nums text-[var(--pb-text-faint)]">
                              {ttl}
                            </span>
                          )}
                          <button
                            type="button"
                            disabled={isReleasing}
                            onClick={() => {
                              setReleasingLeaseId(lease.lease_id);
                              void Promise.resolve(
                                onReleaseLease(lease.lease_id),
                              ).finally(() => setReleasingLeaseId(null));
                            }}
                            title={t("gatekeeper.releaseLease")}
                            className="inline-flex items-center gap-0.5 rounded border border-[var(--pb-border-strong)] bg-[var(--pb-surface)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--pb-text-muted)] transition-transform hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95 disabled:opacity-50"
                          >
                            <Unlock className="h-2.5 w-2.5" />
                            <span>{t("gatekeeper.releaseLease")}</span>
                          </button>
                        </div>
                      </div>

                      <div className="flex items-center justify-between gap-1.5 text-[10px]">
                        <span className="flex min-w-0 items-center gap-1 text-[var(--pb-text-muted)]">
                          <FruitAvatar
                            fruit={lease.agent_avatar}
                            agentId={lease.agent_id}
                            expression="running"
                            size={14}
                            className="shrink-0"
                          />
                          <span className="truncate">{lease.agent_name}</span>
                          <span className="shrink-0 rounded bg-[var(--pb-subtle)] px-1 py-0.2 font-mono text-[9.5px] text-[var(--pb-text-faint)]">
                            {leaseModeLabel(lease.mode, t)}
                          </span>
                        </span>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          {/* Lower Section: Agent Activity (Trajectory) when agent selected, else Recent History */}
          {selectedAgent ? (
            <div className="flex min-h-0 flex-1 flex-col">
              <button
                type="button"
                aria-expanded={!trajectoryCollapsed}
                onClick={() =>
                  setTrajectoryOpenOverride(trajectoryCollapsed)
                }
                className="flex w-full items-center justify-between px-3 py-2 text-left text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--pb-text-muted)] transition-colors hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
              >
                <span className="flex min-w-0 items-center gap-1.5">
                  {trajectoryCollapsed ? (
                    <ChevronRight className="h-3.5 w-3.5 shrink-0 text-[var(--pb-text-faint)]" />
                  ) : (
                    <ChevronDown className="h-3.5 w-3.5 shrink-0 text-[var(--pb-text-faint)]" />
                  )}
                  <span className="truncate">{t("hub.trajectory")}</span>
                </span>
                <span className="shrink-0 font-mono text-[10.5px] font-normal tabular-nums text-[var(--pb-text-faint)]">
                  {selectedAgentTrajectory.length}
                </span>
              </button>

              {!trajectoryCollapsed && (
              <div className="flex-1 overflow-y-auto px-2 pb-3">
                {selectedAgentTrajectory.length === 0 ? (
                  <p className="px-2 py-2 text-xs text-[var(--pb-text-faint)]">
                    No trajectory activity recorded for {selectedAgent.name} yet.
                  </p>
                ) : (
                  <ul className="relative ml-2.5 space-y-0.5 border-l border-[var(--pb-border)] pl-3">
                    {selectedAgentTrajectory.map((ev) => {
                      const isActive =
                        activeLocation?.path === ev.path &&
                        activeLocation?.start_line === ev.start_line &&
                        activeLocation?.agent_id === ev.agent_id &&
                        (activeLocation?.worktree_path ?? null) ===
                          (ev.worktree_path ?? null);

                      return (
                        <li key={ev.id} className="relative">
                          <span
                            className={`absolute top-2.5 -left-[16px] h-1.5 w-1.5 rounded-full ring-2 ring-[var(--pb-surface)] ${trajectoryNodeDotClass(ev.kind)}`}
                            aria-hidden="true"
                          />
                          <button
                            type="button"
                            onClick={() =>
                              onJumpToLocation({
                                path: ev.path,
                                start_line: ev.start_line,
                                end_line: ev.end_line,
                                title: ev.title ?? ev.symbol_name,
                                agent_id: ev.agent_id,
                                worktree_path: ev.worktree_path ?? undefined,
                                branch_name: ev.branch_name ?? undefined,
                              })
                            }
                            title={`${ev.path}:${ev.start_line}-${ev.end_line}${ev.worktree_path ? `\nWorktree: ${ev.worktree_path}` : ""}`}
                            className={`w-full rounded-lg px-2 py-1.5 text-left transition-colors ${
                              isActive
                                ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] ring-1 ring-[var(--pb-border-strong)] shadow-[var(--pb-shadow-sm)]"
                                : "text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                            }`}
                          >
                            <div className="flex items-center justify-between gap-1.5">
                              <span className="flex min-w-0 items-center gap-1.5">
                                <TrajectoryKindLabel kind={ev.kind} />
                                <span className="truncate font-mono text-[11px] font-medium tabular-nums text-[var(--pb-text)]">
                                  {basename(ev.path)}:{ev.start_line}
                                  {ev.end_line > ev.start_line
                                    ? `–${ev.end_line}`
                                    : ""}
                                </span>
                              </span>
                              <span className="shrink-0 font-mono text-[10px] tabular-nums text-[var(--pb-text-faint)]">
                                {formatShortTime(ev.timestamp)}
                              </span>
                            </div>

                            {(ev.symbol_name || ev.branch_name || ev.title) && (
                              <div className="mt-0.5 flex flex-wrap items-center gap-1.5 text-[10.5px] text-[var(--pb-text-muted)]">
                                {ev.symbol_name ? (
                                  <span className="truncate font-mono text-[var(--pb-text-muted)]">
                                    {ev.symbol_name}
                                  </span>
                                ) : (
                                  ev.title && (
                                    <span className="truncate text-[var(--pb-text-muted)]">
                                      {ev.title}
                                    </span>
                                  )
                                )}
                                {ev.branch_name && (
                                  <span className="inline-flex items-center gap-0.5 font-mono text-[10px] text-[var(--pb-text-faint)]">
                                    <GitBranch className="h-2.5 w-2.5" />
                                    {ev.branch_name}
                                  </span>
                                )}
                              </div>
                            )}
                          </button>
                        </li>
                      );
                    })}
                  </ul>
                )}
              </div>
              )}
            </div>
          ) : (
            <div className="flex min-h-0 flex-1 flex-col">
              <div className="flex items-center justify-between gap-2 px-3 py-2 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--pb-text-muted)]">
                <div className="inline-flex items-center gap-1 rounded-md bg-[var(--pb-subtle)] p-0.5 text-[10px] normal-case">
                  <button
                    type="button"
                    onClick={() => setAllAgentsView("files")}
                    className={`rounded px-1.5 py-0.5 font-medium transition-colors ${
                      (allAgentsView === "files" ||
                        (allAgentsView === "auto" &&
                          (history.length > 0 || trajectory.length === 0)))
                        ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                        : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
                    }`}
                  >
                    {t("hub.recentFiles")} ({history.length})
                  </button>
                  <button
                    type="button"
                    onClick={() => setAllAgentsView("trajectory")}
                    className={`rounded px-1.5 py-0.5 font-medium transition-colors ${
                      (allAgentsView === "trajectory" ||
                        (allAgentsView === "auto" &&
                          history.length === 0 &&
                          trajectory.length > 0))
                        ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                        : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
                    }`}
                  >
                    {t("hub.trajectory")} ({trajectory.length})
                  </button>
                </div>
              </div>

              <div className="flex-1 overflow-y-auto px-2 pb-3">
                {allAgentsView === "trajectory" ||
                (allAgentsView === "auto" &&
                  history.length === 0 &&
                  trajectory.length > 0) ? (
                  trajectory.length === 0 ? (
                    <div className="flex items-center gap-2 px-2 py-2 text-xs text-[var(--pb-text-faint)]">
                      <Cpu className="h-3.5 w-3.5 shrink-0 opacity-60" />
                      <span>{t("code.noFileOpen")}</span>
                    </div>
                  ) : (
                    <ul className="relative ml-2.5 space-y-0.5 border-l border-[var(--pb-border)] pl-3">
                      {[...trajectory]
                        .reverse()
                        .slice(0, 60)
                        .map((ev) => {
                          const matchedAgent = agentById.get(ev.agent_id);
                          return (
                            <li key={ev.id} className="relative">
                              <span
                                className="absolute top-2.5 -left-[16px] h-1.5 w-1.5 rounded-full ring-2 ring-[var(--pb-surface)]"
                                style={{
                                  backgroundColor:
                                    matchedAgent?.color ??
                                    ev.agent_color ??
                                    "var(--pb-accent)",
                                }}
                                aria-hidden="true"
                              />
                              <button
                                type="button"
                                onClick={() =>
                                  onJumpToLocation({
                                    path: ev.path,
                                    start_line: ev.start_line,
                                    end_line: ev.end_line,
                                    title: ev.title ?? undefined,
                                    agent_id: ev.agent_id,
                                    worktree_path: ev.worktree_path ?? undefined,
                                    branch_name: ev.branch_name ?? undefined,
                                  })
                                }
                                title={`${ev.agent_name} · ${ev.path}:${ev.start_line}`}
                                className="w-full rounded-lg px-2 py-1.5 text-left text-[var(--pb-text-muted)] transition-colors hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                              >
                                <div className="flex items-center justify-between gap-2">
                                  <span className="flex min-w-0 items-center gap-1.5">
                                    <FruitAvatar
                                      fruit={ev.agent_avatar || matchedAgent?.avatar}
                                      agentId={ev.agent_id}
                                      expression={statusToFruitExpression(
                                        matchedAgent?.status,
                                      )}
                                      size={14}
                                      className="shrink-0"
                                    />
                                    <TrajectoryKindLabel kind={ev.kind} />
                                    <span className="truncate text-[11.5px] font-medium text-[var(--pb-text)]">
                                      {ev.title || basename(ev.path)}
                                    </span>
                                  </span>
                                  <span className="shrink-0 text-[10px] tabular-nums text-[var(--pb-text-faint)]">
                                    {formatRelativeTime(ev.timestamp, nowMs)}
                                  </span>
                                </div>
                                <div className="mt-0.5 flex items-center justify-between gap-1.5 pl-5">
                                  <span className="truncate font-mono text-[10px] text-[var(--pb-text-muted)]">
                                    {ev.path}:{ev.start_line}
                                  </span>
                                  <span className="truncate text-[10px] text-[var(--pb-text-faint)]">
                                    {ev.agent_name}
                                  </span>
                                </div>
                              </button>
                            </li>
                          );
                        })}
                    </ul>
                  )
                ) : history.length === 0 ? (
                  <div className="flex items-center gap-2 px-2 py-2 text-xs text-[var(--pb-text-faint)]">
                    <Cpu className="h-3.5 w-3.5 shrink-0 opacity-60" />
                    <span>{t("code.noFileOpen")}</span>
                  </div>
                ) : (
                  <ul className="relative ml-2.5 space-y-0.5 border-l border-[var(--pb-border)] pl-3">
                    {history.map((loc, idx) => {
                      const isActive =
                        activeLocation?.path === loc.path &&
                        activeLocation?.start_line === loc.start_line &&
                        activeLocation?.opened_at === loc.opened_at;

                      const matchedAgent = agentById.get(loc.agent_id);
                      const branchName =
                        loc.branch_name ?? matchedAgent?.branch_name ?? null;

                      return (
                        <li
                          key={`${loc.path}:${loc.start_line}:${loc.opened_at}:${idx}`}
                          className="relative"
                        >
                          <span
                            className="absolute top-2.5 -left-[16px] h-1.5 w-1.5 rounded-full ring-2 ring-[var(--pb-surface)]"
                            style={{
                              backgroundColor:
                                matchedAgent?.color ??
                                loc.agent_color ??
                                "var(--pb-text-faint)",
                            }}
                            aria-hidden="true"
                          />
                          <button
                            type="button"
                            onClick={() => onSelectLocation(loc)}
                            title={`${loc.path}:${loc.start_line}-${loc.end_line}`}
                            className={`w-full rounded-lg px-2 py-1.5 text-left transition-colors ${
                              isActive
                                ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] ring-1 ring-[var(--pb-border-strong)] shadow-[var(--pb-shadow-sm)]"
                                : "text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                            }`}
                          >
                            <div className="flex items-center justify-between gap-2">
                              <span className="flex min-w-0 items-center gap-1.5">
                                <FruitAvatar
                                  fruit={
                                    loc.agent_avatar ?? matchedAgent?.avatar
                                  }
                                  agentId={loc.agent_id}
                                  expression={statusToFruitExpression(
                                    matchedAgent?.status,
                                  )}
                                  size={14}
                                  className="shrink-0"
                                />
                                <span className="truncate text-[12px] font-medium text-[var(--pb-text)]">
                                  {loc.title || basename(loc.path)}
                                </span>
                              </span>
                              <span className="shrink-0 text-[10px] tabular-nums text-[var(--pb-text-faint)]">
                                {formatRelativeTime(loc.opened_at, nowMs)}
                              </span>
                            </div>
                            <div className="mt-0.5 flex items-center justify-between gap-1.5 pl-5">
                              <span className="truncate font-mono text-[10.5px] tabular-nums text-[var(--pb-text-muted)]">
                                {loc.path}:{loc.start_line}
                                {loc.end_line > loc.start_line
                                  ? `–${loc.end_line}`
                                  : ""}
                              </span>
                              {branchName && (
                                <span className="inline-flex shrink-0 items-center gap-0.5 font-mono text-[10px] text-[var(--pb-text-faint)]">
                                  <GitBranch className="h-2.5 w-2.5" />
                                  {branchName}
                                </span>
                              )}
                            </div>
                          </button>
                        </li>
                      );
                    })}
                  </ul>
                )}
              </div>
            </div>
          )}
        </>
      )}

      {/* Drag resize handle */}
      <div
        onMouseDown={(e) => {
          resizingRef.current = { startX: e.clientX, startWidth: width };
        }}
        className="absolute top-0 right-0 h-full w-1 cursor-col-resize transition-colors hover:bg-[var(--pb-border-strong)]"
        title="Drag to resize Hub sidebar"
      />
    </aside>
  );
}

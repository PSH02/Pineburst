import { useState } from "react";
import { useTranslation } from "../i18n";
import { cleanupWorker } from "../lib/api";
import {
  hubActions,
  useHubStoreSnapshot,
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
  LineDiff,
  QaContext,
  QaEntry,
  RerunVerifyRequest,
  TrajectoryEvent,
  WorkerPoolSnapshot,
} from "../types/pineburst";
import { AskPanel } from "./AskPanel";
import { BoardFeed } from "./BoardFeed";
import { OrchestrationTimeline } from "./OrchestrationTimeline";
import { RaceScorecardSection } from "./RaceScorecard";
import { SteerControl } from "./SteerControl";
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
  hooksEnabled?: boolean;
  pulsesCount?: number;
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
  onDispatchWorker?: (req: DispatchWorkerRequest) => Promise<unknown> | void;
  onAsk?: (req: AskRequest) => Promise<QaEntry>;
  onPinQa?: (id: string, pinned: boolean) => Promise<unknown> | void;
  onDeleteQa?: (id: string) => Promise<unknown> | void;
  onClearAskContext?: () => void;
  onSaveAsResearch?: (qa: QaEntry) => Promise<void>;
}

export function HubSidebar({
  agents,
  selectedAgentId,
  followMode,
  history,
  activeLocation,
  board = [],
  focusedJobId,
  onFocusJob,
  onOpenStream,
  activeFilePath = null,
  workerPool = { enabled: false, models: [], workers: [], jobs: [] },
  activeTab = "agents",
  qaHistory = [],
  askContext = null,
  askFocusNonce,
  onTabChange,
  onSelectLocation = hubActions.selectLocation,
  onJumpToLocation = hubActions.jumpToLocation,
  onPostBoard = hubActions.postBoard,
  onOpenWorkerSettings,
  onResetWorker = hubActions.resetStandbyWorker,
  onRerunVerify,
  onViewDiff,
  onDispatchWorker,
  onAsk = hubActions.ask,
  onPinQa = hubActions.pinQa,
  onDeleteQa = hubActions.deleteQa,
  onClearAskContext = () => hubActions.setAskContext(null),
  onSaveAsResearch,
}: HubSidebarProps) {
  const { t } = useTranslation();
  const { races } = useHubStoreSnapshot();
  const [standbyOpen, setStandbyOpen] = useState(false);
  const workerIds = new Set(workerPool.workers.map((w) => w.id));
  const activeAgents = agents.filter(
    (a) => !workerIds.has(a.id) && a.status !== "idle",
  );
  const activeWorkers = workerPool.workers.filter(
    (w) => w.status === "running" || w.status === "verifying",
  );
  const parked = workerPool.workers.filter(
    (w) => w.status !== "running" && w.status !== "verifying",
  );
  const openPath = (path: string) =>
    onJumpToLocation({ path, start_line: 1, end_line: 1 });
  return (
    <aside className="pb-hub flex w-[272px] shrink-0 flex-col bg-[var(--pb-surface)] text-[var(--pb-text)]">
      <div className="flex h-9 shrink-0 items-center justify-between px-3 text-[11px]">
        <span className="font-medium tracking-wide text-[var(--pb-text-muted)]">
          HUB
        </span>
        <button
          type="button"
          aria-pressed={followMode === "follow"}
          onClick={() =>
            hubActions.setFollowMode(followMode === "follow" ? "pin" : "follow")
          }
          className="rounded px-2 py-1 hover:bg-[var(--pb-hover)]"
        >
          {t(followMode === "follow" ? "hub.follow" : "hub.pin")}
        </button>
      </div>
      <div role="tablist" className="flex shrink-0 px-2 text-xs">
        {(["agents", "board", "ask"] as const).map((tab) => (
          <button
            key={tab}
            role="tab"
            aria-selected={tab === activeTab}
            onClick={() => onTabChange?.(tab)}
            className={`flex-1 rounded-md px-2 py-2 transition-colors ${tab === activeTab ? "bg-[var(--pb-elevated)] font-medium" : "text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)]"}`}
          >
            {tab === "agents"
              ? t("refactor.workers")
              : tab === "board"
                ? "Board"
                : "Ask"}
          </button>
        ))}
      </div>
      {activeTab === "board" ? (
        <>
          <div className="max-h-[46%] shrink-0 overflow-y-auto">
            <OrchestrationTimeline />
            <details className="px-2 py-2">
              <summary className="cursor-pointer text-[11px] text-[var(--pb-text-muted)]">
                Race · {races.length}
              </summary>
              <RaceScorecardSection
                races={races}
                workers={workerPool.workers}
                onInspectFile={(path, wt) =>
                  onJumpToLocation({
                    path,
                    start_line: 1,
                    worktree_path: wt ?? undefined,
                  })
                }
              />
            </details>
          </div>
          <BoardFeed
            messages={board}
            agents={agents}
            workers={workerPool.workers}
            activeFilePath={activeFilePath}
            focusedJobId={focusedJobId}
            onFocusJob={onFocusJob}
            onOpenStream={onOpenStream}
            onPostBoard={onPostBoard}
            onOpenRelatedPath={openPath}
            onResetWorker={onResetWorker}
            onRerunVerify={onRerunVerify}
            onViewDiff={onViewDiff}
            onDispatchWorker={onDispatchWorker}
          />
        </>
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
          onSaveAsResearch={onSaveAsResearch}
        />
      ) : (
        <div className="min-h-0 flex-1 overflow-y-auto px-2 py-2">
          <div className="mb-2 flex items-center justify-between px-1 text-[11px] text-[var(--pb-text-muted)]">
            <span>
              {t("hub.activeAgents")} ·{" "}
              {activeAgents.length + activeWorkers.length}
            </span>
            <button
              type="button"
              onClick={() => onOpenWorkerSettings?.(null)}
              className="px-1 text-[var(--pb-accent)]"
            >
              +
            </button>
          </div>
          {activeAgents.map((a) => (
            <div
              key={a.id}
              className={`rounded-lg px-2 py-2 ${a.id === selectedAgentId ? "bg-[var(--pb-elevated)]" : "hover:bg-[var(--pb-hover)]"}`}
            >
              <button
                type="button"
                onClick={() => hubActions.setSelectedAgentId(a.id)}
                className="flex w-full items-center gap-2 text-left text-xs"
              >
                <span
                  className="h-1.5 w-1.5 rounded-full"
                  style={{ background: a.color }}
                />
                {a.name}
                <span className="ml-auto text-[10px] text-[var(--pb-text-faint)]">
                  {a.status}
                </span>
              </button>
              {a.active_file && (
                <button
                  type="button"
                  onClick={() =>
                    onJumpToLocation({
                      path: a.active_file!,
                      start_line: a.active_line ?? 1,
                    })
                  }
                  className="mt-1 max-w-full truncate pl-3.5 font-mono text-[10px] text-[var(--pb-text-muted)]"
                >
                  {a.active_file}:{a.active_line}
                </button>
              )}
              <SteerControl workerId={a.id} />
            </div>
          ))}
          {activeWorkers.map((w) => {
            const job = workerPool.jobs.find(
              (j) =>
                j.worker_id === w.id &&
                ["running", "verifying"].includes(j.status),
            );
            return (
              <div
                key={w.id}
                className="rounded-lg bg-[var(--pb-elevated)] px-2 py-2"
              >
                <button
                  type="button"
                  onClick={() => job && onFocusJob?.(job.job_id)}
                  className="flex w-full items-center gap-2 text-left text-xs"
                >
                  <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-[var(--pb-accent)]" />
                  {w.display_name}
                  <span className="ml-auto font-mono text-[10px] text-[var(--pb-text-muted)]">
                    {w.tier}
                  </span>
                </button>
                <p className="mt-1 truncate text-[10px] text-[var(--pb-text-muted)]">
                  {job?.task}
                </p>
                <SteerControl workerId={w.id} />
              </div>
            );
          })}
          <details
            open={standbyOpen}
            onToggle={(e) => setStandbyOpen(e.currentTarget.open)}
            className="mt-3"
          >
            <summary className="cursor-pointer px-1 py-2 text-[11px] text-[var(--pb-text-muted)]">
              Standby ($0) · {parked.length}
            </summary>
            {parked.map((w) => (
              <div key={w.id} className="flex items-center gap-1">
                <button
                  type="button"
                  onClick={() =>
                    w.origin === "ephemeral"
                      ? undefined
                      : onOpenWorkerSettings?.(w.id)
                  }
                  className="flex min-w-0 flex-1 items-center justify-between rounded-lg px-2 py-2 text-left text-xs hover:bg-[var(--pb-hover)]"
                >
                  <span className="truncate">{w.display_name}</span>
                  <span className="ml-1 shrink-0 font-mono text-[10px] text-[var(--pb-text-faint)]">
                    {w.origin === "ephemeral"
                      ? "instance"
                      : w.status === "standby"
                        ? w.tier
                        : w.status}
                  </span>
                </button>
                {w.origin === "ephemeral" && (
                  <button
                    type="button"
                    title="Cleanup instance"
                    onClick={() => void cleanupWorker(w.id, true)}
                    className="rounded px-1.5 py-1 text-[11px] text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-danger)]"
                  >
                    ×
                  </button>
                )}
              </div>
            ))}
          </details>
          <details className="mt-3" open>
            <summary className="cursor-pointer px-1 py-2 text-[11px] text-[var(--pb-text-muted)]">
              {t("hub.recentFiles")}
            </summary>
            {history
              .slice(-16)
              .reverse()
              .map((loc, i) => (
                <button
                  key={`${loc.path}:${i}`}
                  type="button"
                  onClick={() => onSelectLocation(loc)}
                  className={`block w-full truncate rounded px-2 py-1.5 text-left font-mono text-[10px] ${activeLocation?.path === loc.path ? "text-[var(--pb-accent)]" : "text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)]"}`}
                >
                  {loc.path}:{loc.start_line}
                </button>
              ))}
          </details>
        </div>
      )}
    </aside>
  );
}

import { useState } from "react";
import {
  Check,
  CheckCircle2,
  Flame,
  Inbox,
  Loader2,
  Play,
  Sparkles,
  Swords,
  Trash2,
  Trophy,
  Wand2,
  X,
} from "lucide-react";
import { hubActions } from "../store/useHubStore";
import type {
  RaceSession,
  SpeculativeItem,
  TasteRule,
  WorkerJob,
  WorkerView,
} from "../types/pineburst";
import { DecisionCard } from "./DecisionCard";
import { WorktreeActions } from "./WorktreeLandModal";

// ============================================================================
// 4-Step Seatbelt Surface Compression Flow Bar (Clean Mode)
// ============================================================================

export function SeatbeltFlowBar({
  inboxCount,
  runningLanesCount,
  readyDecisionCount,
  onSelectStep,
}: {
  inboxCount: number;
  runningLanesCount: number;
  readyDecisionCount: number;
  onSelectStep: (step: "inbox" | "lanes" | "decision" | "land") => void;
}) {
  const steps: Array<{
    id: "inbox" | "lanes" | "decision" | "land";
    num: string;
    label: string;
    badge?: number;
    active?: boolean;
  }> = [
    { id: "inbox", num: "1", label: "Inbox / Prompt", badge: inboxCount },
    {
      id: "lanes",
      num: "2",
      label: "Parallel Lanes",
      badge: runningLanesCount,
      active: runningLanesCount > 0,
    },
    {
      id: "decision",
      num: "3",
      label: "Decision Card",
      badge: readyDecisionCount,
      active: readyDecisionCount > 0 && runningLanesCount === 0,
    },
    { id: "land", num: "4", label: "1-Click Land" },
  ];

  return (
    <div className="flex h-8 shrink-0 items-center justify-between gap-2 border-b border-[var(--pb-border)] bg-[var(--pb-surface)]/80 px-3 text-[11px]">
      <div className="flex min-w-0 items-center gap-1 overflow-x-auto">
        {steps.map((step, idx) => (
          <div key={step.id} className="flex shrink-0 items-center gap-1">
            <button
              type="button"
              onClick={() => onSelectStep(step.id)}
              className={`inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 font-medium transition-colors ${
                step.active
                  ? "bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]"
                  : "text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
              }`}
            >
              <span className="inline-flex h-4 w-4 items-center justify-center rounded-full bg-[var(--pb-subtle)] font-mono text-[9.5px] font-semibold">
                {step.num}
              </span>
              <span>{step.label}</span>
              {step.badge != null && step.badge > 0 && (
                <span className="rounded-full bg-[var(--pb-accent)]/15 px-1.5 font-mono text-[9.5px] font-semibold text-[var(--pb-accent)]">
                  {step.badge}
                </span>
              )}
            </button>
            {idx < steps.length - 1 && (
              <span className="text-[10px] text-[var(--pb-text-faint)]">→</span>
            )}
          </div>
        ))}
      </div>
      <span className="hidden shrink-0 text-[10px] font-medium text-[var(--pb-text-faint)] lg:inline">
        Project Seatbelt · Clean Mode
      </span>
    </div>
  );
}

// ============================================================================
// Engine 2: Best-of-N Agent Race Scorecard & Launcher
// ============================================================================

export function RaceScorecardSection({
  races,
  workers,
  onInspectFile,
}: {
  races: RaceSession[];
  workers: WorkerView[];
  onInspectFile?: (path: string, worktreePath?: string | null) => void;
}) {
  const [goal, setGoal] = useState("");
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [launching, setLaunching] = useState(false);
  const [pickingKey, setPickingKey] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const enabledWorkers = workers.filter(
    (w) => w.enabled && w.status !== "disabled" && w.status !== "exhausted",
  );

  const toggleWorker = (id: string) => {
    setSelectedIds((prev) =>
      prev.includes(id)
        ? prev.filter((x) => x !== id)
        : prev.length >= 3
          ? [...prev.slice(1), id]
          : [...prev, id],
    );
  };

  const handleLaunchRace = async () => {
    const trimmed = goal.trim();
    if (!trimmed || launching) return;
    setLaunching(true);
    setError(null);
    try {
      await hubActions.dispatchRace({
        goal: trimmed,
        worker_ids: selectedIds.length > 0 ? selectedIds : undefined,
        run_adversarial: true,
        wait_for_result: false,
      });
      setGoal("");
    } catch (err: unknown) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLaunching(false);
    }
  };

  const handlePickWinner = async (
    raceId: string,
    workerId: string,
    landWinner: boolean,
  ) => {
    const key = `${raceId}:${workerId}`;
    setPickingKey(key);
    setError(null);
    try {
      await hubActions.selectRaceWinner(raceId, {
        worker_id: workerId,
        cleanup_losers: true,
        land_winner: landWinner,
      });
    } catch (err: unknown) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setPickingKey(null);
    }
  };

  return (
    <section className="space-y-2.5 rounded-2xl border border-[var(--pb-border)] bg-[var(--pb-elevated)] p-3">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-1.5 text-[12px] font-semibold text-[var(--pb-text)]">
          <Swords className="h-3.5 w-3.5 text-[var(--pb-accent)]" />
          <span>Best-of-N Agent Race</span>
        </div>
        <span className="font-mono text-[10px] text-[var(--pb-text-faint)]">
          {enabledWorkers.length} standby
        </span>
      </div>

      {/* Quick Race Launcher */}
      <div className="space-y-1.5">
        <textarea
          rows={2}
          value={goal}
          onChange={(e) => setGoal(e.target.value)}
          placeholder="Enter a task to race 2–3 workers in parallel worktrees…"
          className="w-full resize-none rounded-lg border border-[var(--pb-border)] bg-[var(--pb-surface)] px-2.5 py-1.5 text-[11.5px] text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-accent)] focus:outline-none"
        />
        {enabledWorkers.length > 0 && (
          <div className="flex flex-wrap gap-1">
            {enabledWorkers.map((w) => {
              const active = selectedIds.includes(w.id);
              return (
                <button
                  key={w.id}
                  type="button"
                  onClick={() => toggleWorker(w.id)}
                  className={`rounded-md border px-1.5 py-0.5 text-[10px] font-medium transition-colors ${
                    active
                      ? "border-[var(--pb-accent)] bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]"
                      : "border-[var(--pb-border)] bg-[var(--pb-subtle)] text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
                  }`}
                >
                  {w.display_name}
                  {w.model_family ? ` · ${w.model_family}` : ""}
                </button>
              );
            })}
          </div>
        )}
        <button
          type="button"
          disabled={launching || !goal.trim() || enabledWorkers.length === 0}
          onClick={() => void handleLaunchRace()}
          className="inline-flex w-full items-center justify-center gap-1.5 rounded-lg bg-[var(--pb-primary-bg)] px-3 py-1.5 text-[11.5px] font-semibold text-[var(--pb-primary-text)] hover:bg-[var(--pb-primary-hover)] disabled:cursor-not-allowed disabled:opacity-45"
        >
          {launching ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <Play className="h-3.5 w-3.5" />
          )}
          <span>
            {selectedIds.length > 0
              ? `Launch Race (${selectedIds.length} selected)`
              : "Auto-Race Diverse Models"}
          </span>
        </button>
        {error && <p className="text-[11px] text-[var(--pb-danger)]">{error}</p>}
      </div>

      {/* Race Scorecards */}
      {races.slice(0, 3).map((race) => (
        <div
          key={race.race_id}
          className="space-y-2 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-2.5 text-[11px]"
        >
          <div className="flex items-start justify-between gap-2">
            <div className="min-w-0 flex-1">
              <div className="truncate font-semibold text-[var(--pb-text)]">
                {race.goal}
              </div>
              <div className="font-mono text-[9.5px] text-[var(--pb-text-faint)]">
                {race.race_id} · {race.status}
              </div>
            </div>
            {race.status === "running" && (
              <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin text-[var(--pb-accent)]" />
            )}
          </div>

          <div className="space-y-1.5">
            {race.candidates.map((cand) => {
              const isWinner = race.winner_worker_id === cand.worker_id;
              const isPicking = pickingKey === `${race.race_id}:${cand.worker_id}`;
              return (
                <div
                  key={cand.worker_id}
                  className={`rounded-lg border p-2 ${
                    isWinner
                      ? "border-emerald-500/45 bg-emerald-500/10"
                      : "border-[var(--pb-border)] bg-[var(--pb-elevated)]"
                  }`}
                >
                  <div className="flex items-center justify-between gap-1.5">
                    <div className="flex min-w-0 items-center gap-1.5">
                      {isWinner && (
                        <Trophy className="h-3.5 w-3.5 shrink-0 text-amber-500" />
                      )}
                      <span className="truncate font-semibold text-[var(--pb-text)]">
                        {cand.worker_name}
                      </span>
                      <span className="rounded bg-[var(--pb-subtle)] px-1 font-mono text-[9.5px] text-[var(--pb-text-muted)]">
                        {cand.model_family}
                      </span>
                    </div>
                    <span className="font-mono text-[11px] font-bold text-[var(--pb-accent)]">
                      {cand.composite_score.toFixed(1)}
                    </span>
                  </div>

                  {/* Comparative Metrics Row */}
                  <div className="mt-1.5 flex flex-wrap items-center gap-1.5 font-mono text-[9.5px]">
                    <span
                      className={`rounded px-1 py-0.2 ${
                        cand.verified
                          ? "bg-emerald-500/15 text-emerald-600 dark:text-emerald-300"
                          : "bg-[var(--pb-subtle)] text-[var(--pb-text-muted)]"
                      }`}
                    >
                      verify: {cand.verified ? "✓" : cand.status}
                    </span>
                    <span
                      className={`rounded px-1 py-0.2 ${
                        cand.battle_tested
                          ? "bg-amber-500/15 text-amber-600 dark:text-amber-300"
                          : "bg-[var(--pb-subtle)] text-[var(--pb-text-muted)]"
                      }`}
                    >
                      breaker: {cand.breaker_survival_score}
                    </span>
                    <span className="rounded bg-[var(--pb-subtle)] px-1 py-0.2 text-[var(--pb-text-muted)]">
                      +{cand.diff_stat.insertions}/-{cand.diff_stat.deletions}
                    </span>
                    <span className="rounded bg-[var(--pb-subtle)] px-1 py-0.2 text-[var(--pb-text-muted)]">
                      arch: {cand.arch_guard_violations}
                    </span>
                    <span className="rounded bg-[var(--pb-subtle)] px-1 py-0.2 text-[var(--pb-text-muted)]">
                      {(cand.duration_ms / 1000).toFixed(1)}s · ${cand.estimated_cost_usd.toFixed(3)}
                    </span>
                  </div>

                  {cand.decision_summary && (
                    <div className="mt-1.5">
                      <DecisionCard
                        summary={cand.decision_summary}
                        compact
                        onInspectFile={onInspectFile}
                      />
                    </div>
                  )}

                  {race.status === "completed" && !race.winner_worker_id && (
                    <div className="mt-2 flex items-center gap-1.5">
                      <button
                        type="button"
                        disabled={isPicking}
                        onClick={() =>
                          void handlePickWinner(race.race_id, cand.worker_id, true)
                        }
                        className="inline-flex flex-1 items-center justify-center gap-1 rounded-md bg-[var(--pb-accent-soft)] px-2 py-1 text-[10.5px] font-semibold text-[var(--pb-accent)] hover:opacity-90 disabled:opacity-50"
                      >
                        <Trophy className="h-3 w-3" />
                        <span>Pick Winner & Land</span>
                      </button>
                      <button
                        type="button"
                        disabled={isPicking}
                        onClick={() =>
                          void handlePickWinner(race.race_id, cand.worker_id, false)
                        }
                        className="rounded-md border border-[var(--pb-border)] px-2 py-1 text-[10.5px] text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)]"
                      >
                        Keep Only
                      </button>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      ))}
    </section>
  );
}

// ============================================================================
// Engine 4: Speculative Ready Inbox
// ============================================================================

export function SpeculativeInboxSection({
  items,
  onInspectFile,
}: {
  items: SpeculativeItem[];
  onInspectFile?: (path: string, worktreePath?: string | null) => void;
}) {
  const readyItems = items.filter((i) => i.status === "ready");
  if (readyItems.length === 0) return null;

  return (
    <section className="space-y-2 rounded-2xl border border-[var(--pb-accent)]/35 bg-[var(--pb-elevated)] p-3">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-1.5 text-[12px] font-semibold text-[var(--pb-text)]">
          <Inbox className="h-3.5 w-3.5 text-[var(--pb-accent)]" />
          <span>Ready Inbox (Speculative)</span>
        </div>
        <span className="rounded-full bg-[var(--pb-accent-soft)] px-1.5 py-0.2 font-mono text-[10px] font-semibold text-[var(--pb-accent)]">
          {readyItems.length}
        </span>
      </div>

      <div className="space-y-2">
        {readyItems.map((item) => (
          <div
            key={item.id}
            className="space-y-2 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-2.5 text-[11px]"
          >
            <div className="flex items-start justify-between gap-2">
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-1.5">
                  <span className="rounded bg-[var(--pb-accent-soft)] px-1.5 py-0.2 font-mono text-[9.5px] font-semibold text-[var(--pb-accent)]">
                    {item.trigger}
                  </span>
                  {item.battle_tested && (
                    <span className="inline-flex items-center gap-0.5 text-[10px] font-semibold text-emerald-600 dark:text-emerald-300">
                      <Flame className="h-3 w-3" /> Battle-Tested
                    </span>
                  )}
                </div>
                <div className="mt-1 font-semibold text-[var(--pb-text)]">
                  {item.title}
                </div>
                <p className="text-[10.5px] text-[var(--pb-text-muted)]">
                  {item.summary}
                </p>
              </div>
              <button
                type="button"
                title="Discard shadow worktree"
                onClick={() => void hubActions.discardSpeculative(item.id)}
                className="rounded-md p-1 text-[var(--pb-text-faint)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-danger)]"
              >
                <Trash2 className="h-3.5 w-3.5" />
              </button>
            </div>

            {item.decision_summary && (
              <DecisionCard
                summary={item.decision_summary}
                compact
                onInspectFile={onInspectFile}
              />
            )}

            <div className="flex flex-wrap items-center gap-1.5">
              <WorktreeActions
                path={item.worktree_path}
                workerId={item.worker_id}
                jobId={item.job_id}
                verified={item.verified}
              />
            </div>
          </div>
        ))}
      </div>
    </section>
  );
}

// ============================================================================
// Engine 3: Taste & Memory Compiler Rules Card
// ============================================================================

export function TasteCompilerSection({ rules }: { rules: TasteRule[] }) {
  const [compiling, setCompiling] = useState(false);
  const [busyId, setBusyId] = useState<string | null>(null);

  const visibleRules = rules.filter((r) => r.status !== "dismissed");
  const pendingCount = visibleRules.filter((r) => r.status === "pending").length;

  const handleCompile = async () => {
    setCompiling(true);
    try {
      await hubActions.compileTaste(1);
    } finally {
      setCompiling(false);
    }
  };

  const handleDecide = async (
    id: string,
    approve: boolean,
    scope: "repo" | "global" = "repo",
  ) => {
    setBusyId(id);
    try {
      await hubActions.decideTasteRule(id, {
        approve,
        scope,
        add_to_arch_guard: approve,
      });
    } finally {
      setBusyId(null);
    }
  };

  return (
    <section className="space-y-2 rounded-2xl border border-[var(--pb-border)] bg-[var(--pb-elevated)] p-3">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-1.5 text-[12px] font-semibold text-[var(--pb-text)]">
          <Wand2 className="h-3.5 w-3.5 text-[var(--pb-accent)]" />
          <span>Taste & Memory Compiler</span>
          {pendingCount > 0 && (
            <span className="rounded-full bg-amber-500/15 px-1.5 font-mono text-[9.5px] font-semibold text-amber-600 dark:text-amber-300">
              {pendingCount} new
            </span>
          )}
        </div>
        <button
          type="button"
          disabled={compiling}
          onClick={() => void handleCompile()}
          className="inline-flex items-center gap-1 rounded-md border border-[var(--pb-border)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] disabled:opacity-50"
        >
          {compiling ? (
            <Loader2 className="h-3 w-3 animate-spin" />
          ) : (
            <Sparkles className="h-3 w-3" />
          )}
          <span>Compile</span>
        </button>
      </div>

      {visibleRules.length === 0 ? (
        <p className="text-[11px] text-[var(--pb-text-faint)]">
          Inline reviews, race winner choices, and denied commands automatically compile into reusable rules for every model.
        </p>
      ) : (
        <div className="space-y-1.5">
          {visibleRules.slice(0, 6).map((rule) => (
            <div
              key={rule.id}
              className="rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-2 text-[11px]"
            >
              <div className="flex items-center justify-between gap-1.5">
                <span className="font-semibold text-[var(--pb-text)]">
                  {rule.title}
                </span>
                <span
                  className={`rounded px-1.5 py-0.2 font-mono text-[9.5px] ${
                    rule.status === "approved"
                      ? "bg-emerald-500/15 text-emerald-600 dark:text-emerald-300"
                      : "bg-amber-500/15 text-amber-600 dark:text-amber-300"
                  }`}
                >
                  {rule.status === "approved" ? `${rule.scope} ✓` : "proposed"}
                </span>
              </div>
              <p className="mt-0.5 text-[10.5px] text-[var(--pb-text-muted)]">
                {rule.instruction}
              </p>
              {rule.status === "pending" && (
                <div className="mt-1.5 flex items-center gap-1">
                  <button
                    type="button"
                    disabled={busyId === rule.id}
                    onClick={() => void handleDecide(rule.id, true, "repo")}
                    className="inline-flex items-center gap-1 rounded-md bg-[var(--pb-accent-soft)] px-2 py-0.5 text-[10px] font-semibold text-[var(--pb-accent)] hover:opacity-90"
                  >
                    <Check className="h-3 w-3" /> Approve (Repo)
                  </button>
                  <button
                    type="button"
                    disabled={busyId === rule.id}
                    onClick={() => void handleDecide(rule.id, true, "global")}
                    className="inline-flex items-center gap-1 rounded-md border border-[var(--pb-border)] px-2 py-0.5 text-[10px] font-medium text-[var(--pb-text)] hover:bg-[var(--pb-hover)]"
                  >
                    <CheckCircle2 className="h-3 w-3" /> Global
                  </button>
                  <button
                    type="button"
                    disabled={busyId === rule.id}
                    onClick={() => void handleDecide(rule.id, false, rule.scope)}
                    className="ml-auto rounded-md p-1 text-[var(--pb-text-faint)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-danger)]"
                    title="Dismiss rule"
                  >
                    <X className="h-3 w-3" />
                  </button>
                </div>
              )}
            </div>
          ))}
        </div>
      )}
    </section>
  );
}

// Helper to surface latest DecisionSummary from jobs
export function LatestDecisionHighlight({
  jobs,
  onInspectFile,
}: {
  jobs: WorkerJob[];
  onInspectFile?: (path: string, worktreePath?: string | null) => void;
}) {
  const latestWithDecision = jobs.find((j) => j.decision_summary != null);
  if (!latestWithDecision?.decision_summary) return null;
  return (
    <div className="mb-2.5">
      <DecisionCard
        summary={latestWithDecision.decision_summary}
        compact
        onInspectFile={onInspectFile}
        onRunBreaker={(wt, wid, jid) =>
          hubActions.runAdversarialVerify({
            worktree_path: wt,
            builder_worker_id: wid,
            job_id: jid,
            force: true,
          })
        }
      />
    </div>
  );
}

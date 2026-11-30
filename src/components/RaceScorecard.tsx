import { Loader2, Play, Swords, Trophy } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "../i18n";
import { hubActions } from "../store/useHubStore";
import type { RaceSession, WorkerView } from "../types/pineburst";
import { DecisionCard } from "./DecisionCard";
import { WorktreeActions } from "./WorktreeLandModal";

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
  const { t } = useTranslation();
  const [absorb, setAbsorb] = useState(false);
  const [loserNotes, setLoserNotes] = useState("");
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
        absorb_from_losers: absorb,
        loser_notes: loserNotes.trim() || null,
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

      <label className="flex items-center gap-2 text-xs text-[var(--pb-text-muted)]">
        <input
          type="checkbox"
          checked={absorb}
          onChange={(e) => setAbsorb(e.target.checked)}
        />
        {t("refactor.absorb")}
      </label>
      {absorb && (
        <input
          value={loserNotes}
          onChange={(e) => setLoserNotes(e.target.value)}
          placeholder={t("refactor.loserNotes")}
          className="w-full rounded bg-[var(--pb-bg)] p-2 text-xs text-[var(--pb-text)]"
        />
      )}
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
        {error && (
          <p className="text-[11px] text-[var(--pb-danger)]">{error}</p>
        )}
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
              const isPicking =
                pickingKey === `${race.race_id}:${cand.worker_id}`;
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
                      {(cand.duration_ms / 1000).toFixed(1)}s · $
                      {cand.estimated_cost_usd.toFixed(3)}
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

                  {isWinner && cand.worktree_path && (
                    <WorktreeActions
                      path={cand.worktree_path}
                      workerId={cand.worker_id}
                      jobId={cand.job_id}
                      verified={cand.verified}
                    />
                  )}
                  {race.status === "completed" && !race.winner_worker_id && (
                    <div className="mt-2 flex items-center gap-1.5">
                      <button
                        type="button"
                        disabled={isPicking || !cand.verified}
                        onClick={() =>
                          void handlePickWinner(
                            race.race_id,
                            cand.worker_id,
                            false,
                          )
                        }
                        className="inline-flex flex-1 items-center justify-center gap-1 rounded-md bg-[var(--pb-accent-soft)] px-2 py-1 text-[10.5px] font-semibold text-[var(--pb-accent)] hover:opacity-90 disabled:opacity-50"
                      >
                        <Trophy className="h-3 w-3" />
                        <span>Select winner</span>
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

import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronRight,
  Loader2,
  X,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "../i18n";
import { hubActions, useHubStoreSnapshot } from "../store/useHubStore";
import type {
  OrchestrationAction,
  OrchestrationPhase,
  OrchestrationRun,
} from "../types/pineburst";
import { SteerControl } from "./SteerControl";
import { WorktreeActions } from "./WorktreeLandModal";

/** Main pipeline steps shown in the timeline (Escalating/Adversarial render as markers). */
const PIPELINE: OrchestrationPhase[] = [
  "orient",
  "plan",
  "execute",
  "verify",
  "adversarial",
  "decision",
  "ready_to_land",
];

const STOPPED: OrchestrationPhase[] = [
  "awaiting_approval",
  "ready_to_land",
  "failed",
  "cancelled",
];

const buttonClass =
  "rounded-lg border border-[var(--pb-border-strong)] px-2.5 py-1 text-xs font-medium hover:bg-[var(--pb-hover)] disabled:cursor-not-allowed disabled:opacity-50";
const primaryClass = `${buttonClass} bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]`;

function phaseIndex(phase: OrchestrationPhase): number {
  switch (phase) {
    case "escalating":
      return PIPELINE.indexOf("execute");
    case "awaiting_approval":
      return PIPELINE.indexOf("decision");
    case "failed":
    case "cancelled":
      return -1;
    default:
      return PIPELINE.indexOf(phase);
  }
}

/** Furthest pipeline step the run reached (used for failed/cancelled runs). */
function reachedIndex(run: OrchestrationRun): number {
  return run.history.reduce(
    (max, h) => Math.max(max, phaseIndex(h.phase)),
    phaseIndex(run.phase),
  );
}

function pickRun(runs: OrchestrationRun[]): OrchestrationRun | null {
  return runs.find((r) => !STOPPED.includes(r.phase)) ?? runs[0] ?? null;
}

export function OrchestrationTimeline() {
  const { t } = useTranslation();
  const { orchestrationRuns, connected, workerPool } = useHubStoreSnapshot();
  const [dismissed, setDismissed] = useState<string | null>(null);
  const [expanded, setExpanded] = useState(false);
  const [busy, setBusy] = useState<OrchestrationAction | null>(null);
  const [error, setError] = useState<string | null>(null);

  const run = useMemo(() => pickRun(orchestrationRuns), [orchestrationRuns]);
  const [nowMs, setNowMs] = useState(Date.now);
  const running = run && !STOPPED.includes(run.phase);
  useEffect(() => {
    if (!running) return;
    const id = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [running]);
  if (!run || run.run_id === dismissed) return null;

  const stopped = STOPPED.includes(run.phase);
  const reached = reachedIndex(run);
  const current = phaseIndex(run.phase);
  const escalated = run.history.some((h) => h.phase === "escalating");
  const passed = run.subtasks.filter(
    (s) => s.status === "verified" || s.status === "done",
  ).length;
  const landable = run.subtasks.filter((s) => s.worktree_path);
  const hasFailedSubtasks =
    run.subtasks.some((s) => s.status === "failed") ||
    run.adversarial_result?.findings.some(
      (f) => (f.triage ?? "must_fix") === "must_fix",
    ) === true;
  const canApprove =
    !hasFailedSubtasks &&
    ((run.phase === "awaiting_approval" && !run.agent_handoff) ||
      (run.phase === "ready_to_land" && !run.approved));
  const canRetry = run.phase === "failed" || run.phase === "awaiting_approval";

  function act(action: OrchestrationAction) {
    if (!run) return;
    setBusy(action);
    setError(null);
    void hubActions
      .orchestrationAction(run.run_id, action)
      .catch((err: unknown) => setError(String(err)))
      .finally(() => setBusy(null));
  }

  const tone =
    run.phase === "failed"
      ? "text-[var(--pb-danger)]"
      : run.phase === "ready_to_land"
        ? "text-[var(--pb-success,var(--pb-accent))]"
        : run.phase === "awaiting_approval"
          ? "text-[var(--pb-warning,var(--pb-accent))]"
          : "text-[var(--pb-text-muted)]";

  return (
    <section
      aria-label={t("orchestration.title")}
      className="border-b border-[var(--pb-border)] bg-[var(--pb-subtle)] px-2.5 py-2 text-xs"
    >
      <div
        className="mb-2 flex h-9 items-center gap-1 text-center text-[9px] text-[var(--pb-text-muted)]"
        aria-label="Swarm organization"
      >
        <span className="min-w-0 flex-1">
          <span className="block truncate">{t("refactor.coordinator")}</span>
          <span className="font-mono text-[var(--pb-accent)]">
            {workerPool.workers.find(
              (w) => w.enabled && w.role.toLowerCase().includes("coordinat"),
            )?.tier ?? "engine"}
          </span>
        </span>
        <span className="text-[var(--pb-text-faint)]">→</span>
        <span className="min-w-0 flex-1">
          <span className="block truncate">
            {t("refactor.workers")} ×{run.subtasks.length}
          </span>
          <span className="font-mono text-[var(--pb-accent)]">
            {Array.from(
              new Set(run.subtasks.map((s) => s.tier ?? "standard")),
            ).join("/")}
          </span>
        </span>
        <span className="text-[var(--pb-text-faint)]">→</span>
        <span className="min-w-0 flex-1">
          <span className="block truncate">{t("refactor.verifier")}</span>
          <span className="font-mono">
            {workerPool.workers.find(
              (w) => w.id === run.adversarial_result?.breaker_worker_id,
            )?.tier ?? "—"}
          </span>
        </span>
        <span className="min-w-0 flex-1 text-[var(--pb-text-faint)]">
          <span className="block">
            {t("refactor.parked")}{" "}
            {workerPool.workers.filter((w) => w.status === "standby").length}
          </span>
          <span className="font-mono">$0</span>
        </span>
      </div>
      <div className="flex items-start gap-1.5">
        <button
          type="button"
          className="mt-0.5 shrink-0 text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
          aria-expanded={expanded}
          aria-label={t("orchestration.details")}
          onClick={() => setExpanded((v) => !v)}
        >
          {expanded ? (
            <ChevronDown className="h-3.5 w-3.5" />
          ) : (
            <ChevronRight className="h-3.5 w-3.5" />
          )}
        </button>
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5">
            <span className="text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--pb-text-muted)]">
              {t("orchestration.title")}
            </span>
            <span className="rounded bg-[var(--pb-elevated)] px-1 font-mono text-[10px]">
              {run.playbook}
            </span>
            <span className={`ml-auto shrink-0 font-medium ${tone}`}>
              {!stopped && (
                <Loader2 className="mr-1 inline h-3 w-3 animate-spin" />
              )}
              {t(`orchestration.phase.${run.phase}`)}
            </span>
          </div>
          <p className="mt-0.5 truncate text-[var(--pb-text)]" title={run.goal}>
            {run.goal}
          </p>
        </div>
        {stopped && (
          <button
            type="button"
            className="mt-0.5 shrink-0 text-[var(--pb-text-faint)] hover:text-[var(--pb-text)]"
            aria-label={t("orchestration.dismiss")}
            onClick={() => setDismissed(run.run_id)}
          >
            <X className="h-3.5 w-3.5" />
          </button>
        )}
      </div>

      <ol
        className="mt-2 flex items-center gap-0.5"
        aria-label={t("orchestration.timeline")}
      >
        {PIPELINE.map((step, i) => {
          const done =
            i < current ||
            (stopped && i <= reached && run.phase === "ready_to_land");
          const active = i === current && !stopped;
          const failedHere =
            (run.phase === "failed" || run.phase === "cancelled") &&
            i === reached;
          const color = failedHere
            ? "bg-[var(--pb-danger)]"
            : done || (stopped && i <= reached)
              ? "bg-[var(--pb-accent)]"
              : active
                ? "bg-[var(--pb-accent)] animate-pulse"
                : "bg-[var(--pb-border-strong)]";
          return (
            <li
              key={step}
              className="flex min-w-0 flex-1 flex-col items-center gap-0.5"
              title={t(`orchestration.phase.${step}`)}
            >
              <span className={`h-1 w-full rounded-full ${color}`} />
              <span className="w-full truncate text-center text-[9px] text-[var(--pb-text-faint)]">
                {t(`orchestration.phase.${step}`)}
              </span>
            </li>
          );
        })}
      </ol>

      <div className="mt-1.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[10px] text-[var(--pb-text-muted)]">
        <span>
          {t("orchestration.subtasks", { passed, total: run.subtasks.length })}
        </span>
        <span>{run.mode}</span>
        <span className="font-mono">
          {(
            ((run.finished_at ? Date.parse(run.finished_at) : nowMs) -
              Date.parse(run.created_at)) /
            1000
          ).toFixed(1)}
          s · $
          {workerPool.jobs
            .filter(
              (j) =>
                j.requested_by === `orchestrator:${run.run_id}` ||
                run.subtasks.some((s) => s.job_id === j.job_id),
            )
            .reduce((sum, j) => sum + (j.estimated_cost_usd ?? 0), 0)
            .toFixed(4)}
        </span>
        {escalated && <span>{t("orchestration.escalated")}</span>}
        {run.adversarial_result && (
          <span>
            {t("orchestration.breaker", {
              status: run.adversarial_result.status,
            })}
          </span>
        )}
      </div>

      {run.subtasks
        .filter(
          (s) =>
            s.worker_id &&
            (s.status === "running" || run.phase === "awaiting_approval"),
        )
        .map((s) => (
          <SteerControl key={s.subtask_id} workerId={s.worker_id!} />
        ))}
      {run.warnings.length > 0 && (
        <p className="mt-1 flex items-start gap-1 text-[10px] text-[var(--pb-text-muted)]">
          <AlertTriangle className="mt-px h-3 w-3 shrink-0" />
          <span className="line-clamp-2">
            {run.warnings[run.warnings.length - 1]}
          </span>
        </p>
      )}
      {run.error && run.phase === "failed" && (
        <p className="mt-1 line-clamp-2 break-words text-[10px] text-[var(--pb-danger)]">
          {run.error}
        </p>
      )}

      {expanded && (
        <div className="mt-2 space-y-1 rounded-lg bg-[var(--pb-elevated)] p-2 text-[11px]">
          {run.subtasks.map((st) => (
            <div key={st.subtask_id} className="flex items-start gap-1.5">
              {st.status === "verified" || st.status === "done" ? (
                <Check className="mt-0.5 h-3 w-3 shrink-0 text-[var(--pb-accent)]" />
              ) : st.status === "running" ? (
                <Loader2 className="mt-0.5 h-3 w-3 shrink-0 animate-spin" />
              ) : (
                <span className="mt-1 h-2 w-2 shrink-0 rounded-full bg-[var(--pb-border-strong)]" />
              )}
              <div className="min-w-0">
                <p className="truncate" title={st.task}>
                  {st.task}
                </p>
                <p className="text-[10px] text-[var(--pb-text-faint)]">
                  {st.attempts
                    .map((a) => `${a.worker_id}(${a.tier}):${a.status}`)
                    .join(" → ") || "—"}
                </p>
              </div>
            </div>
          ))}
          {run.lever_results.map((l) => (
            <p
              key={l.lever_id}
              className="text-[10px] text-[var(--pb-text-muted)]"
            >
              {l.lever_id}:{" "}
              {l.skipped ? t("orchestration.skipped") : l.passed ? "✓" : "✗"}
            </p>
          ))}
          {run.agent_handoff && (
            <pre className="max-h-40 overflow-auto whitespace-pre-wrap text-[10px] text-[var(--pb-text-muted)]">
              {run.agent_handoff}
            </pre>
          )}
        </div>
      )}

      {
        <div className="mt-2 flex flex-wrap items-center gap-1.5">
          {run.phase === "ready_to_land" && (
            <span className="text-[10px] text-[var(--pb-text-muted)]">
              {run.approved
                ? t("orchestration.approvedHint")
                : t("orchestration.readyHint")}
            </span>
          )}
          {canApprove && (
            <button
              type="button"
              className={primaryClass}
              disabled={!connected || busy !== null}
              onClick={() => act("approve")}
            >
              {busy === "approve" ? (
                <Loader2 className="inline h-3 w-3 animate-spin" />
              ) : (
                t("orchestration.approve")
              )}
            </button>
          )}
          {run.phase === "ready_to_land" &&
            run.approved &&
            landable.map((st) => (
              <WorktreeActions
                key={st.subtask_id}
                path={st.worktree_path as string}
                workerId={st.worker_id}
                jobId={st.job_id}
                verified={st.verified}
              />
            ))}
          {canRetry && !run.agent_handoff && (
            <>
              <button
                type="button"
                className={buttonClass}
                disabled={!connected || busy !== null}
                onClick={() => act("retry")}
              >
                {t("orchestration.retry")}
              </button>
              <button
                type="button"
                className={buttonClass}
                disabled={!connected || busy !== null}
                onClick={() => act("escalate")}
              >
                {t("orchestration.escalate")}
              </button>
            </>
          )}
          {(!stopped ||
            run.phase === "awaiting_approval" ||
            run.phase === "failed") && (
            <button
              type="button"
              className={buttonClass}
              disabled={!connected || busy !== null}
              onClick={() => act("cancel")}
            >
              {t("orchestration.cancel")}
            </button>
          )}
          {error && (
            <span
              role="alert"
              className="break-words text-[10px] text-[var(--pb-danger)]"
            >
              {error}
            </span>
          )}
        </div>
      }
    </section>
  );
}

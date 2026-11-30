import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  FileDiff,
  Flame,
  Loader2,
  ShieldAlert,
  ShieldCheck,
} from "lucide-react";
import { useState } from "react";
import { useTranslation } from "../i18n";
import { hubActions } from "../store/useHubStore";
import type { DecisionSeverity, DecisionSummary } from "../types/pineburst";

interface DecisionCardProps {
  summary: DecisionSummary;
  compact?: boolean;
  onTeachDiff?: (summary: DecisionSummary) => void;
  onInspectFile?: (path: string, worktreePath?: string | null) => void;
  onRunBreaker?: (
    worktreePath: string,
    workerId?: string | null,
    jobId?: string | null,
  ) => Promise<unknown> | void;
}

function severityStyle(sev: DecisionSeverity): string {
  switch (sev) {
    case "high":
      return "border-[var(--pb-danger)]/35 bg-[var(--pb-danger-soft)] text-[var(--pb-danger)]";
    case "medium":
      return "border-[var(--pb-warning)]/35 bg-[var(--pb-warning-soft)] text-amber-700 dark:text-amber-300";
    case "low":
    default:
      return "border-[var(--pb-border)] bg-[var(--pb-subtle)] text-[var(--pb-text-muted)]";
  }
}

export function DecisionCard({
  summary,
  compact = false,
  onTeachDiff,
  onInspectFile,
  onRunBreaker,
}: DecisionCardProps) {
  const { t } = useTranslation();
  const [diffExpanded, setDiffExpanded] = useState(false);
  const [runningBreaker, setRunningBreaker] = useState(false);

  const handleRunBreaker = async () => {
    if (!onRunBreaker || !summary.worktree_path || runningBreaker) return;
    setRunningBreaker(true);
    try {
      await onRunBreaker(
        summary.worktree_path,
        summary.worker_id,
        summary.job_id,
      );
    } finally {
      setRunningBreaker(false);
    }
  };

  const diffProof = summary.proofs.find((p) => p.kind === "diff_snapshot");

  return (
    <div className="rounded-xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] p-3 text-xs shadow-[var(--pb-shadow-sm)]">
      {/* Header: Trust Badge + Headline + Blast Radius */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5">
          {summary.battle_tested ? (
            <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-emerald-500/40 bg-emerald-500/15 px-2 py-0.5 text-[10.5px] font-semibold text-emerald-600 dark:text-emerald-300">
              <Flame className="h-3 w-3" />
              Battle-Tested ✓
            </span>
          ) : summary.verified ? (
            <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[var(--pb-accent)]/35 bg-[var(--pb-accent-soft)] px-2 py-0.5 text-[10.5px] font-semibold text-[var(--pb-accent)]">
              <ShieldCheck className="h-3 w-3" />
              Verified ✓
            </span>
          ) : (
            <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[var(--pb-warning)]/35 bg-[var(--pb-warning-soft)] px-2 py-0.5 text-[10.5px] font-medium text-amber-700 dark:text-amber-300">
              <AlertTriangle className="h-3 w-3" />
              Review Needed
            </span>
          )}
          <span className="truncate font-semibold text-[var(--pb-text)]">
            {summary.headline}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1.5 font-mono text-[10.5px]">
          <span className="text-emerald-600 dark:text-emerald-400">
            +{summary.diff_stat.insertions}
          </span>
          <span className="text-rose-600 dark:text-rose-400">
            -{summary.diff_stat.deletions}
          </span>
          <span className="text-[var(--pb-text-faint)]">
            ({summary.diff_stat.files_changed || summary.changed_files.length}f)
          </span>
        </div>
      </div>

      {/* Top 3 Decisions */}
      {summary.top_decisions.length > 0 && (
        <div className="mt-2.5 space-y-1.5">
          <div className="text-[10px] font-semibold uppercase tracking-[0.06em] text-[var(--pb-text-faint)]">
            Top Decisions ({summary.top_decisions.length})
          </div>
          {summary.top_decisions.map((dec) => (
            <div
              key={dec.id}
              className="flex items-start justify-between gap-2 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-surface)] px-2.5 py-1.5"
            >
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-1.5">
                  <span
                    className={`rounded px-1.5 py-0.2 text-[9.5px] font-semibold uppercase border ${severityStyle(dec.severity)}`}
                  >
                    {dec.severity}
                  </span>
                  {dec.irreversible && (
                    <span className="rounded bg-[var(--pb-danger-soft)] px-1 py-0.2 text-[9px] font-semibold text-[var(--pb-danger)]">
                      irreversible
                    </span>
                  )}
                  <span className="font-medium text-[var(--pb-text)]">
                    {dec.title}
                  </span>
                </div>
                <p className="mt-0.5 text-[11px] text-[var(--pb-text-muted)]">
                  {dec.impact}
                </p>
                {dec.detail && !compact && (
                  <code className="mt-1 block truncate rounded bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)]">
                    {dec.detail}
                  </code>
                )}
              </div>
              {dec.path && onInspectFile && (
                <button
                  type="button"
                  onClick={() =>
                    onInspectFile(dec.path!, summary.worktree_path)
                  }
                  className="shrink-0 rounded-md border border-[var(--pb-border)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-accent)] hover:bg-[var(--pb-hover)]"
                >
                  {dec.path.split("/").pop()}
                </button>
              )}
            </div>
          ))}
        </div>
      )}

      {summary.adversarial_result && (
        <div className="mt-2 space-y-1">
          {(["must_fix", "consider", "dismissed"] as const).map((triage) => {
            const findings = summary.adversarial_result!.findings.filter(
              (f) => (f.triage ?? "must_fix") === triage,
            );
            return (
              <details
                key={triage}
                open={triage !== "dismissed"}
                className="rounded-lg bg-[var(--pb-subtle)] px-2 py-1"
              >
                <summary className="cursor-pointer font-medium text-[var(--pb-text-muted)]">
                  {t(
                    triage === "must_fix"
                      ? "refactor.mustFix"
                      : triage === "consider"
                        ? "refactor.consider"
                        : "refactor.dismissed",
                  )}{" "}
                  <span className="ml-1 font-mono text-[var(--pb-text-faint)]">
                    {findings.length}
                  </span>
                </summary>
                {findings.map((f, i) => (
                  <div key={i} className="py-1.5">
                    <strong className="text-[var(--pb-text)]">{f.title}</strong>
                    <p className="text-[var(--pb-text-muted)]">{f.detail}</p>
                    {f.path && (
                      <button
                        type="button"
                        onClick={() =>
                          onInspectFile?.(f.path!, summary.worktree_path)
                        }
                        className="font-mono text-[var(--pb-accent)]"
                      >
                        {f.path}
                      </button>
                    )}
                    {triage === "dismissed" && (
                      <p className="mt-1 text-[var(--pb-text-faint)]">
                        {f.dismiss_reason}
                      </p>
                    )}
                  </div>
                ))}
              </details>
            );
          })}
        </div>
      )}
      {/* Behavioral Proofs */}
      {summary.proofs.length > 0 && (
        <div className="mt-2.5 flex flex-wrap gap-1.5">
          {summary.proofs.map((proof, idx) => (
            <div
              key={`${proof.kind}-${idx}`}
              title={proof.summary}
              className={`inline-flex items-center gap-1 rounded-lg border px-2 py-0.5 text-[10.5px] ${
                proof.passed
                  ? "border-[var(--pb-accent)]/30 bg-[var(--pb-accent-soft)]/60 text-[var(--pb-text)]"
                  : "border-[var(--pb-danger)]/30 bg-[var(--pb-danger-soft)]/60 text-[var(--pb-danger)]"
              }`}
            >
              {proof.passed ? (
                <CheckCircle2 className="h-3 w-3 shrink-0 text-[var(--pb-accent)]" />
              ) : (
                <ShieldAlert className="h-3 w-3 shrink-0 text-[var(--pb-danger)]" />
              )}
              <span className="font-medium">{proof.title}</span>
              {proof.duration_ms != null && (
                <span className="font-mono text-[9.5px] text-[var(--pb-text-faint)]">
                  {(proof.duration_ms / 1000).toFixed(1)}s
                </span>
              )}
            </div>
          ))}
        </div>
      )}

      {/* Collapsible Diff Preview + Quick Actions */}
      <div className="mt-2.5 flex flex-wrap items-center justify-between gap-2 border-t border-[var(--pb-border)] pt-2">
        <button
          type="button"
          onClick={() => setDiffExpanded((v) => !v)}
          className="inline-flex items-center gap-1 text-[11px] font-medium text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
        >
          {diffExpanded ? (
            <ChevronDown className="h-3.5 w-3.5" />
          ) : (
            <ChevronRight className="h-3.5 w-3.5" />
          )}
          <FileDiff className="h-3 w-3" />
          <span>
            {diffExpanded
              ? "Hide Diff Preview"
              : `Inspect Diff (${summary.changed_files.length} files)`}
          </span>
        </button>

        <div className="flex items-center gap-1.5">
          {summary.changed_files.length > 0 && (
            <button
              type="button"
              onClick={() => (onTeachDiff ?? hubActions.openTeachDiff)(summary)}
              className="rounded px-2 py-0.5 text-[var(--pb-accent)] hover:bg-[var(--pb-hover)]"
            >
              {t("refactor.teachDiff")}
            </button>
          )}
          {onRunBreaker && summary.worktree_path && !summary.battle_tested && (
            <button
              type="button"
              disabled={runningBreaker}
              onClick={() => void handleRunBreaker()}
              className="inline-flex items-center gap-1 rounded-md border border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-text)] hover:bg-[var(--pb-hover)] disabled:opacity-50"
            >
              {runningBreaker ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <Flame className="h-3 w-3 text-amber-500" />
              )}
              <span>Run Breaker</span>
            </button>
          )}
          {onInspectFile && summary.changed_files[0] && (
            <button
              type="button"
              onClick={() =>
                onInspectFile(summary.changed_files[0], summary.worktree_path)
              }
              className="inline-flex items-center gap-1 rounded-md bg-[var(--pb-accent-soft)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-accent)] hover:opacity-90"
            >
              Open in Viewer
            </button>
          )}
        </div>
      </div>

      {diffExpanded && (
        <div className="mt-2 space-y-1.5 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-surface)] p-2">
          {summary.changed_files.length > 0 && (
            <div className="flex flex-wrap gap-1">
              {summary.changed_files.map((file) => (
                <button
                  key={file}
                  type="button"
                  onClick={() => onInspectFile?.(file, summary.worktree_path)}
                  className="rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)] hover:border-[var(--pb-accent)] hover:text-[var(--pb-accent)]"
                >
                  {file}
                </button>
              ))}
            </div>
          )}
          {diffProof &&
            (diffProof.before_snapshot || diffProof.after_snapshot) && (
              <div className="grid grid-cols-1 gap-1.5 font-mono text-[10px] sm:grid-cols-2">
                {diffProof.before_snapshot && (
                  <pre className="overflow-x-auto rounded bg-rose-500/10 p-1.5 text-rose-700 dark:text-rose-300">
                    {diffProof.before_snapshot}
                  </pre>
                )}
                {diffProof.after_snapshot && (
                  <pre className="overflow-x-auto rounded bg-emerald-500/10 p-1.5 text-emerald-700 dark:text-emerald-300">
                    {diffProof.after_snapshot}
                  </pre>
                )}
              </div>
            )}
        </div>
      )}
    </div>
  );
}

import { FileDiff, Send, Terminal } from "lucide-react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { useTranslation } from "../i18n";
import { hubActions, useHubStoreSnapshot } from "../store/useHubStore";
import type {
  AgentSession,
  BoardMessage,
  BoardPostRequest,
  DispatchWorkerRequest,
  RerunVerifyRequest,
  WorkerView,
} from "../types/pineburst";
import { DecisionCard } from "./DecisionCard";
import { SteerControl } from "./SteerControl";
import { WorktreeActions } from "./WorktreeLandModal";
interface BoardFeedProps {
  messages: BoardMessage[];
  agents: AgentSession[];
  workers?: WorkerView[];
  activeFilePath: string | null;
  focusedJobId?: string | null;
  onOpenStream?: (id: string) => void;
  onFocusJob?: (id: string) => void;
  onPostBoard: (req: BoardPostRequest) => Promise<unknown> | void;
  onOpenRelatedPath: (path: string, agentId?: string) => void;
  onResetWorker?: (id: string) => Promise<unknown> | void;
  onRetryWithWorker?: (
    id: string,
    task: string,
    path?: string | null,
  ) => Promise<unknown> | void;
  onRerunVerify?: (
    id: string,
    req?: RerunVerifyRequest,
  ) => Promise<unknown> | void;
  onViewDiff?: (
    path: string,
    workerId?: string,
    worktreePath?: string | null,
  ) => void;
  onDispatchWorker?: (req: DispatchWorkerRequest) => Promise<unknown> | void;
}
// The collaboration board has three event families. Other telemetry stays in its owning view.
const EVENTS = new Set([
  "worker_evidence",
  "orchestration_run",
  "orchestration_approved",
  "orchestration_steer",
  "race_completed",
  "race_started",
  "race_winner_selected",
  "adversarial_gate",
  "worker_dispatch_failed",
]);
export function BoardFeed({
  messages,
  agents,
  workers = [],
  activeFilePath,
  focusedJobId,
  onOpenStream,
  onFocusJob,
  onPostBoard,
  onOpenRelatedPath,
  onRerunVerify,
  onViewDiff,
}: BoardFeedProps) {
  const { t } = useTranslation();
  const { workerPool } = useHubStoreSnapshot();
  const [draft, setDraft] = useState(""),
    [target, setTarget] = useState(""),
    [sending, setSending] = useState(false),
    [error, setError] = useState<string | null>(null);
  const [nowMs, setNowMs] = useState(Date.now);
  const running = workerPool.jobs.some((j) =>
    ["running", "verifying"].includes(j.status),
  );
  useEffect(() => {
    if (!running) return;
    const id = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [running]);
  const end = useRef<HTMLDivElement>(null),
    scroll = useRef<HTMLDivElement>(null);
  const visible = messages.filter(
    (m) => !m.metadata?.kind || EVENTS.has(String(m.metadata.kind)),
  );
  useEffect(() => {
    const el = scroll.current;
    if (el && el.scrollHeight - el.scrollTop - el.clientHeight < 180)
      end.current?.scrollIntoView({ block: "end" });
  }, [messages]);
  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!draft.trim() || sending) return;
    setSending(true);
    setError(null);
    try {
      await onPostBoard({
        from_agent: "user",
        to_agent: target || null,
        content: draft.trim(),
        related_path: activeFilePath,
      });
      setDraft("");
    } catch (e) {
      setError(String(e));
    } finally {
      setSending(false);
    }
  }
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div ref={scroll} className="min-h-0 flex-1 overflow-y-auto">
        {!visible.length && (
          <p className="p-3 text-xs text-[var(--pb-text-muted)]">
            {t("refactor.boardEmpty")}
          </p>
        )}
        {visible.map((m) => {
          const meta = m.metadata;
          const jobId = typeof meta?.job_id === "string" ? meta.job_id : null;
          const job = workerPool.jobs.find((j) => j.job_id === jobId);
          const workerId =
            job?.worker_id ??
            (typeof meta?.worker_id === "string"
              ? meta.worker_id
              : m.from_agent);
          const decision = job?.decision_summary;
          return (
            <article
              key={m.id}
              className={`space-y-1.5 border-b border-[var(--pb-border)] p-3 text-xs ${jobId === focusedJobId ? "bg-[var(--pb-accent-soft)]" : ""}`}
            >
              <div className="flex items-center justify-between gap-2 text-[11px]">
                <strong className="truncate text-[var(--pb-text)]">
                  {agents.find((a) => a.id === m.from_agent)?.name ??
                    m.from_agent}
                  {m.to_agent ? ` → @${m.to_agent}` : ""}
                </strong>
                <time
                  dateTime={m.timestamp}
                  title={m.timestamp}
                  className="shrink-0 text-[var(--pb-text-faint)]"
                >
                  {new Date(m.timestamp).toLocaleTimeString([], {
                    hour: "2-digit",
                    minute: "2-digit",
                  })}
                </time>
              </div>
              <p className="whitespace-pre-wrap break-words text-[var(--pb-text-muted)]">
                {job && ["running", "verifying"].includes(job.status)
                  ? job.task.split("\n\n")[0]
                  : m.content}
              </p>
              {m.related_path && (
                <button
                  type="button"
                  onClick={() =>
                    onOpenRelatedPath(m.related_path!, m.from_agent)
                  }
                  className="max-w-full truncate font-mono text-[10px] text-[var(--pb-accent)]"
                >
                  @{m.related_path}
                </button>
              )}
              {job && (
                <>
                  <div className="font-mono text-[10px] text-[var(--pb-text-muted)]">
                    {job.routed_tier ??
                      workers.find((w) => w.id === workerId)?.tier}{" "}
                    ·{" "}
                    {(
                      ((job.finished_at ? Date.parse(job.finished_at) : nowMs) -
                        Date.parse(job.started_at)) /
                      1000
                    ).toFixed(1)}
                    s · ${job.estimated_cost_usd?.toFixed(4) ?? "—"}
                  </div>
                  <div className="flex flex-wrap gap-2 text-[11px] text-[var(--pb-accent)]">
                    <button
                      type="button"
                      onClick={() => onFocusJob?.(job.job_id)}
                    >
                      {t("refactor.inspect")}
                    </button>
                    {job.stream_run_id && (
                      <button
                        type="button"
                        onClick={() => onOpenStream?.(job.stream_run_id!)}
                      >
                        <Terminal className="inline h-3 w-3" />{" "}
                        {t("refactor.log")}
                      </button>
                    )}
                    {job.worktree_path && (
                      <button
                        type="button"
                        onClick={() =>
                          onViewDiff?.(
                            job.changed_files[0] ?? "",
                            workerId,
                            job.worktree_path,
                          )
                        }
                      >
                        <FileDiff className="inline h-3 w-3" /> Diff
                      </button>
                    )}
                    {job.verify_cmd &&
                      !["running", "verifying"].includes(job.status) && (
                        <button
                          type="button"
                          onClick={() => {
                            setError(null);
                            void Promise.resolve(
                              onRerunVerify?.(workerId, { job_id: job.job_id }),
                            ).catch((e) => setError(String(e)));
                          }}
                        >
                          {t("refactor.verify")}
                        </button>
                      )}
                  </div>
                  {decision && (
                    <DecisionCard
                      summary={decision}
                      compact
                      onInspectFile={(path, wt) =>
                        onViewDiff?.(path, workerId, wt)
                      }
                      onRunBreaker={(wt, w, j) =>
                        hubActions.runAdversarialVerify({
                          worktree_path: wt,
                          builder_worker_id: w,
                          job_id: j,
                        })
                      }
                    />
                  )}
                  {["running", "verifying"].includes(job.status) && (
                    <SteerControl workerId={workerId} />
                  )}
                  {job.worktree_path && (
                    <WorktreeActions
                      path={job.worktree_path}
                      workerId={workerId}
                      jobId={job.job_id}
                      verified={job.verified}
                    />
                  )}
                </>
              )}
            </article>
          );
        })}
        <div ref={end} />
      </div>
      <form
        onSubmit={(e) => void submit(e)}
        className="space-y-1.5 border-t border-[var(--pb-border)] p-2"
      >
        <select
          aria-label={t("refactor.recipient")}
          value={target}
          onChange={(e) => setTarget(e.target.value)}
          className="w-full rounded border border-[var(--pb-border)] bg-[var(--pb-bg)] p-1 text-xs text-[var(--pb-text)]"
        >
          <option value="">{t("refactor.everyone")}</option>
          {Array.from(
            new Map([
              ...agents.map((a) => [a.id, a.name] as const),
              ...workers.map((w) => [w.id, w.display_name] as const),
            ]).entries(),
          ).map(([id, name]) => (
            <option key={id} value={id}>
              @{name}
            </option>
          ))}
        </select>
        <div className="flex items-end gap-1">
          <textarea
            rows={2}
            aria-label={t("refactor.message")}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
                e.preventDefault();
                e.currentTarget.form?.requestSubmit();
              }
            }}
            className="min-w-0 flex-1 resize-none rounded border border-[var(--pb-border)] bg-[var(--pb-bg)] p-2 text-xs text-[var(--pb-text)]"
          />
          <button
            disabled={sending || !draft.trim()}
            aria-label={t("refactor.send")}
            className="rounded bg-[var(--pb-accent-soft)] p-2 text-[var(--pb-accent)] disabled:opacity-40"
          >
            <Send className="h-4 w-4" />
          </button>
        </div>
        {error && (
          <p role="alert" className="text-xs text-[var(--pb-danger)]">
            {error}
          </p>
        )}
      </form>
    </div>
  );
}

import { AlertTriangle, ShieldCheck, X } from "lucide-react";
import { useEffect, useId, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "../i18n";
import {
  discardWorktree,
  getWorktreeAvailability,
  landWorktree,
  preflightWorktree,
} from "../lib/api";
import { hubActions, useHubStoreSnapshot } from "../store/useHubStore";
import type {
  WorktreeAvailability,
  WorktreeLandMode,
  WorktreeLandRequest,
  WorktreePreflightRequest,
  WorktreePreflightResponse,
} from "../types/pineburst";
import { DecisionCard } from "./DecisionCard";

const buttonClass =
  "rounded-lg border border-[var(--pb-border-strong)] px-2.5 py-1 text-xs font-medium hover:bg-[var(--pb-hover)] disabled:cursor-not-allowed disabled:opacity-50";
const primaryClass = `${buttonClass} bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]`;
const dangerClass = `${buttonClass} bg-[var(--pb-danger-soft)] text-[var(--pb-danger)]`;
const warningClass =
  "rounded-lg bg-[var(--pb-warning-soft)] p-2.5 text-[var(--pb-text)]";

export function WorktreeActions({
  path,
  workerId,
  jobId,
  verified,
}: {
  path: string;
  workerId?: string | null;
  jobId?: string | null;
  verified?: boolean;
}) {
  const { t } = useTranslation();
  const { connected, workspaceRoot, workerPool, worktreeRevision } =
    useHubStoreSnapshot();
  const [availability, setAvailability] = useState<WorktreeAvailability | null>(
    null,
  );
  const [action, setAction] = useState<{
    kind: "land" | "discard";
    request: WorktreePreflightRequest;
    verified: boolean;
  } | null>(null);
  const [landing, setLanding] = useState(false);
  const [landingError, setLandingError] = useState<string | null>(null);
  const currentJob = workerPool.jobs.find((job) => job.worktree_path === path);
  const evidenceJob = jobId
    ? workerPool.jobs.find((job) => job.job_id === jobId)
    : currentJob;
  const workerStatus = workerPool.workers.find(
    (worker) => worker.id === (workerId ?? currentJob?.worker_id),
  )?.status;
  const evidenceStatus = evidenceJob?.land_status;
  const currentJobId = currentJob?.job_id;
  const currentJobStatus = currentJob?.status;

  useEffect(() => {
    setAvailability(null);
    setAction(null);
    setLandingError(null);
  }, [path, workerId, jobId, workspaceRoot]);

  useEffect(() => {
    if (!connected) return;
    let active = true;
    void getWorktreeAvailability({
      worktree_path: path,
      worker_id: workerId,
      job_id: jobId,
    })
      .then((result) => {
        if (active) setAvailability(result);
      })
      .catch(() => {
        if (active) setAvailability(null);
      });
    return () => {
      active = false;
    };
  }, [
    connected,
    path,
    workerId,
    jobId,
    workspaceRoot,
    worktreeRevision,
    evidenceStatus,
    currentJobId,
    currentJobStatus,
    workerStatus,
  ]);

  const status = evidenceStatus ?? availability?.status;
  const finished = status === "landed" || status === "discarded";
  const available =
    connected &&
    availability?.available &&
    !finished &&
    workerStatus !== "running" &&
    workerStatus !== "verifying";

  function openAction(kind: "land" | "discard") {
    if (!availability?.available) return;
    setLandingError(null);
    setAction({
      kind,
      request: {
        worktree_path: path,
        worker_id: availability.worker_id,
        job_id: availability.job_id,
      },
      verified: verified ?? availability.verified,
    });
  }

  function startLanding(request: WorktreeLandRequest) {
    setAction(null);
    setLanding(true);
    setLandingError(null);
    void landWorktree(request)
      .then(() =>
        setAvailability(
          (current) =>
            current && { ...current, status: "landed", available: false },
        ),
      )
      .catch((err: unknown) => setLandingError(String(err)))
      .finally(() => setLanding(false));
  }

  return (
    <>
      {finished && (
        <span className="rounded-md bg-[var(--pb-subtle)] px-2 py-1 text-xs font-medium">
          {t(status === "landed" ? "worktree.landed" : "worktree.discarded")}
        </span>
      )}
      {available && (
        <>
          <button
            type="button"
            className={primaryClass}
            disabled={landing}
            onClick={() => openAction("land")}
          >
            {t("worktree.land")}
          </button>
          <button
            type="button"
            className={dangerClass}
            disabled={landing}
            onClick={() => openAction("discard")}
          >
            {t("worktree.discard")}
          </button>
        </>
      )}
      {landingError && (
        <span
          role="alert"
          className="break-words text-xs text-[var(--pb-danger)]"
        >
          {landingError}
        </span>
      )}
      {action && (
        <WorktreeLandModal
          action={action.kind}
          request={action.request}
          verified={action.verified}
          onClose={() => setAction(null)}
          onLand={startLanding}
          onDone={(status) => {
            setAvailability(
              (current) => current && { ...current, status, available: false },
            );
            setAction(null);
          }}
        />
      )}
    </>
  );
}

function WorktreeLandModal({
  action,
  request,
  verified,
  onClose,
  onLand,
  onDone,
}: {
  action: "land" | "discard";
  request: WorktreePreflightRequest;
  verified: boolean;
  onClose: () => void;
  onLand: (request: WorktreeLandRequest) => void;
  onDone: (status: "discarded") => void;
}) {
  const { t } = useTranslation();
  const { workerPool, config } = useHubStoreSnapshot();
  const verifyCommand = workerPool.default_verify_cmd?.trim();
  const titleId = useId();
  const [preview, setPreview] = useState<WorktreePreflightResponse | null>(
    null,
  );
  const [mode, setMode] = useState<WorktreeLandMode>("squash_merge");
  const [commitMessage, setCommitMessage] = useState("");
  const [cleanup, setCleanup] = useState(true);
  const [verify, setVerify] = useState(true);
  const [allowDirty, setAllowDirty] = useState(false);
  const [automerge, setAutomerge] = useState(
    Boolean(config.git?.pr_automerge_label),
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const { worktree_path, worker_id, job_id } = request;

  useEffect(() => {
    if (action !== "land") return;
    let active = true;
    void preflightWorktree({ worktree_path, worker_id, job_id })
      .then((result) => {
        if (!active) return;
        setPreview(result);
        setCommitMessage(result.default_commit_message);
      })
      .catch((err: unknown) => {
        if (active) setError(String(err));
      });
    return () => {
      active = false;
    };
  }, [action, worktree_path, worker_id, job_id]);

  useEffect(() => {
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !busy) onClose();
    };
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, [busy, onClose]);

  const canLand =
    preview &&
    (mode === "squash_merge"
      ? preview.can_land_squash
      : mode === "push_pr"
        ? preview.has_changes
        : preview.can_land_patch && (!preview.target_dirty || allowDirty));

  async function execute(sendToWorker = false) {
    setBusy(true);
    setError(null);
    try {
      if (sendToWorker && worker_id && preview) {
        const result = await hubActions.dispatchStandbyWorker({
          worker_id,
          task: `@${worker_id} ${t("worktree.rebaseTask", { branch: preview.target_branch })}\n${preview.conflicts.join("\n")}`,
        });
        if (result.reason && !result.job_id) {
          setError(result.reason);
          return;
        }
        onClose();
      } else if (action === "discard") {
        await discardWorktree(request);
        onDone("discarded");
      } else {
        onLand({
          ...request,
          mode,
          commit_message: commitMessage,
          cleanup,
          run_post_verify: Boolean(verifyCommand && verify),
          allow_dirty_target: mode === "apply_patch" && allowDirty,
          automerge: mode === "push_pr" ? automerge : undefined,
        });
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  return createPortal(
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-4 backdrop-blur-xs"
      role="dialog"
      aria-modal="true"
      aria-labelledby={titleId}
    >
      <div className="flex max-h-[90vh] w-full max-w-xl flex-col rounded-2xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-lg)]">
        <header className="flex items-center justify-between border-b border-[var(--pb-border)] px-5 py-4">
          <h2 id={titleId} className="text-sm font-semibold">
            {t(action === "land" ? "worktree.land" : "worktree.discard")}
          </h2>
          <button
            type="button"
            disabled={busy}
            aria-label={t("common.close")}
            onClick={onClose}
            className="rounded-lg p-1 hover:bg-[var(--pb-hover)]"
          >
            <X className="h-4 w-4" />
          </button>
        </header>
        <div className="space-y-3 overflow-y-auto p-5 text-xs">
          <p className="break-all font-mono text-[var(--pb-text-muted)]">
            {worktree_path}
          </p>
          {action === "discard" ? (
            <p className={warningClass}>{t("worktree.discardWarning")}</p>
          ) : (
            <>
              {!verified && (
                <p className={warningClass}>
                  <AlertTriangle className="mr-1 inline h-4 w-4" />
                  {t("worktree.unverified")}
                </p>
              )}
              {!preview && !error && <p role="status">{t("common.loading")}</p>}
              {preview && (
                <>
                  <div className="space-y-1 rounded-lg border border-[var(--pb-border)] p-3">
                    <p>
                      {t("worktree.target")}{" "}
                      <strong className="font-mono">
                        {preview.target_branch}
                      </strong>
                    </p>
                    {preview.target_dirty ? (
                      <details className="text-[var(--pb-warning)]">
                        <summary>{t("worktree.dirtyTarget")}</summary>
                        <FileList files={preview.target_dirty_files} />
                      </details>
                    ) : (
                      <p>{t("worktree.cleanTarget")}</p>
                    )}
                    <p>
                      {t("worktree.stats", {
                        inserts: preview.diff_stat.insertions,
                        deletes: preview.diff_stat.deletions,
                        files: preview.diff_stat.files_changed,
                        commits: preview.ahead_commits,
                        uncommitted: preview.uncommitted_files.length,
                      })}
                    </p>
                  </div>
                  {preview.decision_summary && (
                    <DecisionCard
                      summary={preview.decision_summary}
                      compact
                      onTeachDiff={(summary) => {
                        hubActions.openTeachDiff(summary);
                        onClose();
                      }}
                      onRunBreaker={(wt, wid, jid) =>
                        hubActions.runAdversarialVerify({
                          worktree_path: wt,
                          builder_worker_id: wid,
                          job_id: jid,
                          force: true,
                        })
                      }
                    />
                  )}
                  {preview.warning && (
                    <p className={warningClass}>{preview.warning}</p>
                  )}
                  {preview.conflicts.length > 0 ? (
                    <div className={warningClass}>
                      <strong>{t("worktree.preflightConflict")}</strong>
                      <FileList files={preview.conflicts} />
                    </div>
                  ) : (
                    <p className="font-medium text-[var(--pb-accent)]">
                      {t("worktree.preflightClean")}
                    </p>
                  )}
                  {preview.protected_files_touched.length > 0 && (
                    <div className={warningClass}>
                      <strong>{t("worktree.protected")}</strong>
                      <FileList files={preview.protected_files_touched} />
                    </div>
                  )}
                  {!preview.has_changes && preview.conflicts.length === 0 && (
                    <p>{t("worktree.noChanges")}</p>
                  )}
                  {preview.has_changes &&
                    !preview.can_land_patch &&
                    preview.conflicts.length === 0 && (
                      <p className={warningClass}>
                        {t("worktree.patchBlocked")}
                      </p>
                    )}
                  <fieldset className="space-y-2" disabled={busy}>
                    <label className="flex items-center gap-2">
                      <input
                        type="radio"
                        checked={mode === "squash_merge"}
                        onChange={() => setMode("squash_merge")}
                      />
                      {t("worktree.modeSquash")}
                    </label>
                    {mode === "squash_merge" && (
                      <label className="block space-y-1">
                        <span>{t("worktree.commitMessage")}</span>
                        <input
                          value={commitMessage}
                          onChange={(event) =>
                            setCommitMessage(event.target.value)
                          }
                          className="w-full rounded-lg border border-[var(--pb-border)] bg-[var(--pb-surface)] p-2"
                        />
                      </label>
                    )}
                    <label className="flex items-center gap-2">
                      <input
                        type="radio"
                        checked={mode === "apply_patch"}
                        onChange={() => setMode("apply_patch")}
                      />
                      {t("worktree.modePatch")}
                    </label>
                    {mode === "apply_patch" && preview.target_dirty && (
                      <label className="flex items-center gap-2">
                        <input
                          type="checkbox"
                          checked={allowDirty}
                          onChange={(event) =>
                            setAllowDirty(event.target.checked)
                          }
                        />
                        {t("worktree.allowDirty")}
                      </label>
                    )}
                    <label className="flex items-center gap-2">
                      <input
                        type="radio"
                        checked={mode === "push_pr"}
                        onChange={() => setMode("push_pr")}
                      />
                      {t("worktree.modePushPr")}
                    </label>
                    {mode === "push_pr" && (
                      <div className="space-y-2 pl-5">
                        <label className="block space-y-1">
                          <span>{t("worktree.commitMessage")}</span>
                          <input
                            value={commitMessage}
                            onChange={(event) =>
                              setCommitMessage(event.target.value)
                            }
                            className="w-full rounded-lg border border-[var(--pb-border)] bg-[var(--pb-surface)] p-2"
                          />
                        </label>
                        <label className="flex items-center gap-2">
                          <input
                            type="checkbox"
                            checked={automerge}
                            onChange={(event) =>
                              setAutomerge(event.target.checked)
                            }
                          />
                          {t("worktree.prAutomerge")}
                        </label>
                        {
                          <div className="flex items-center gap-1.5 rounded-lg border border-[var(--pb-accent)]/30 bg-[var(--pb-accent-soft)]/60 px-2.5 py-1.5 text-[11px] text-[var(--pb-accent)]">
                            <ShieldCheck className="h-3.5 w-3.5 shrink-0" />
                            <span>
                              PR Verification Receipt will be attached
                              automatically (verify, Breaker, blast radius, arch
                              guard).
                            </span>
                          </div>
                        }
                      </div>
                    )}
                    <label className="flex items-center gap-2">
                      <input
                        type="checkbox"
                        checked={cleanup}
                        onChange={(event) => setCleanup(event.target.checked)}
                      />
                      {t("worktree.cleanup")}
                    </label>
                    {verifyCommand && (
                      <label
                        className="flex items-center gap-2"
                        title={verifyCommand}
                      >
                        <input
                          type="checkbox"
                          checked={verify}
                          onChange={(event) => setVerify(event.target.checked)}
                        />
                        {t("worktree.verify")}
                      </label>
                    )}
                  </fieldset>
                </>
              )}
            </>
          )}
          {error && (
            <p role="alert" className="break-words text-[var(--pb-danger)]">
              {error}
            </p>
          )}
        </div>
        <footer className="flex flex-wrap justify-end gap-2 border-t border-[var(--pb-border)] px-5 py-3">
          <button
            type="button"
            autoFocus
            disabled={busy}
            onClick={onClose}
            className={buttonClass}
          >
            {t("common.cancel")}
          </button>
          {Boolean(preview?.conflicts.length && worker_id) && (
            <button
              type="button"
              disabled={busy}
              onClick={() => void execute(true)}
              className={buttonClass}
            >
              {t("worktree.requestRebase")}
            </button>
          )}
          <button
            type="button"
            disabled={busy || (action === "land" && !canLand)}
            onClick={() => void execute()}
            className={action === "land" ? primaryClass : dangerClass}
          >
            {busy
              ? t("common.loading")
              : t(action === "land" ? "worktree.land" : "worktree.discard")}
          </button>
        </footer>
      </div>
    </div>,
    document.body,
  );
}

function FileList({ files }: { files: string[] }) {
  return (
    <ul className="mt-1 max-h-24 list-inside list-disc overflow-y-auto break-all font-mono">
      {files.map((file) => (
        <li key={file}>{file}</li>
      ))}
    </ul>
  );
}

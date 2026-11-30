import { useState } from "react";
import { useTranslation } from "../i18n";
import { hubActions, useHubStoreSnapshot } from "../store/useHubStore";
export function SteerControl({ workerId }: { workerId: string }) {
  const { t } = useTranslation();
  const { orchestrationRuns } = useHubStoreSnapshot();
  const [open, setOpen] = useState(false),
    [instruction, setInstruction] = useState("");
  const [busy, setBusy] = useState(false),
    [error, setError] = useState<string | null>(null);
  const run = orchestrationRuns.find(
    (r) =>
      !["cancelled", "failed", "ready_to_land"].includes(r.phase) &&
      r.subtasks.some(
        (s) =>
          s.worker_id === workerId &&
          ["running", "failed", "pending"].includes(s.status),
      ),
  );
  const subtask = run?.subtasks.find(
    (s) =>
      s.worker_id === workerId &&
      ["running", "failed", "pending"].includes(s.status),
  );
  if (!run || !subtask) return null;
  return (
    <div className="mt-1 text-[11px]">
      <button
        type="button"
        onClick={() => setOpen(!open)}
        className="text-[var(--pb-accent)]"
      >
        {t("refactor.steer")}
      </button>
      {open && (
        <form
          className="mt-1 flex flex-wrap gap-1"
          onSubmit={(e) => {
            e.preventDefault();
            if (!instruction.trim() || busy) return;
            setBusy(true);
            setError(null);
            void hubActions
              .orchestrationAction(run.run_id, "steer", undefined, {
                target_subtask_id: subtask.subtask_id,
                instruction: instruction.trim(),
              })
              .then(() => {
                setInstruction("");
                setOpen(false);
              })
              .catch((e) => setError(String(e)))
              .finally(() => setBusy(false));
          }}
        >
          <input
            autoFocus
            aria-label={t("refactor.steer")}
            value={instruction}
            onChange={(e) => setInstruction(e.target.value)}
            className="min-w-0 flex-1 rounded border border-[var(--pb-border)] bg-[var(--pb-bg)] px-2 py-1 text-[var(--pb-text)]"
          />
          <button
            disabled={busy || !instruction.trim()}
            className="rounded bg-[var(--pb-accent-soft)] px-2 text-[var(--pb-accent)] disabled:opacity-50"
          >
            {t("refactor.send")}
          </button>
        </form>
      )}
      {error && (
        <p role="alert" className="text-[var(--pb-danger)]">
          {error}
        </p>
      )}
    </div>
  );
}

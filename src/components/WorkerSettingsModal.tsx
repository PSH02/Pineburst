import { X } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "../i18n";
import { detectEnvironment, registerWorker } from "../lib/api";
import type {
  EnvironmentDetectResult,
  WorkerConfig,
  WorkerView,
} from "../types/pineburst";
import {
  buildCliWorkerConfig,
  buildLocalServerWorkerConfig,
} from "../utils/workerDefaults";
export interface WorkerSettingsModalProps {
  open: boolean;
  workers: WorkerView[];
  initialWorkerId?: string | null;
  onClose: () => void;
}
export function WorkerSettingsModal({
  open,
  workers,
  initialWorkerId,
  onClose,
}: WorkerSettingsModalProps) {
  const { t } = useTranslation();
  const [detected, setDetected] = useState<EnvironmentDetectResult | null>(
      null,
    ),
    [draft, setDraft] = useState<WorkerConfig | null>(null),
    [busy, setBusy] = useState(false),
    [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (!open) return;
    let active = true;
    setError(null);
    setDraft(workers.find((w) => w.id === initialWorkerId) ?? null);
    void detectEnvironment()
      .then((d) => {
        if (active) setDetected(d);
      })
      .catch((e) => {
        if (active) setError(String(e));
      });
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", key);
    return () => {
      active = false;
      window.removeEventListener("keydown", key);
    };
  }, [open, initialWorkerId, onClose]);
  if (!open) return null;
  const openaiRunner =
    draft?.runner?.type === "openai_compatible" ? draft.runner : null;
  const candidates = [
    ...(detected?.cli_agents ?? []).map((a) =>
      buildCliWorkerConfig(a, detected?.suggested_verify_cmd?.command ?? null),
    ),
    ...(detected?.local_servers ?? []).map((s) =>
      buildLocalServerWorkerConfig(
        s,
        s.models[0] ?? "",
        detected?.suggested_verify_cmd?.command ?? null,
      ),
    ),
  ];
  const options = Array.from(
    new Map([...candidates, ...workers].map((w) => [w.id, w])).values(),
  );
  const input =
    "w-full rounded-md bg-[var(--pb-bg)] px-2 py-2 text-xs text-[var(--pb-text)] outline-none focus:ring-1 focus:ring-[var(--pb-accent)]";
  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4"
      onClick={onClose}
    >
      <section
        role="dialog"
        aria-modal="true"
        aria-label={t("refactor.workers")}
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-lg rounded-xl bg-[var(--pb-surface)] p-5 shadow-xl"
      >
        <div className="mb-4 flex items-center justify-between">
          <strong className="text-[var(--pb-text)]">
            {t("refactor.workers")}
          </strong>
          <button
            autoFocus
            type="button"
            onClick={onClose}
            aria-label={t("common.close")}
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        <select
          aria-label={t("refactor.detect")}
          value={draft?.id ?? ""}
          onChange={(e) =>
            setDraft(options.find((w) => w.id === e.target.value) ?? null)
          }
          className={input}
        >
          <option value="">{t("refactor.detect")}</option>
          {options.map((w) => (
            <option key={w.id} value={w.id}>
              {w.display_name}
            </option>
          ))}
        </select>
        {draft && (
          <form
            className="mt-3 space-y-3"
            onSubmit={async (e) => {
              e.preventDefault();
              setBusy(true);
              setError(null);
              try {
                await registerWorker(draft);
                onClose();
              } catch (e) {
                setError(String(e));
              } finally {
                setBusy(false);
              }
            }}
          >
            <label className="block space-y-1 text-xs text-[var(--pb-text-muted)]">
              {t("refactor.role")}
              <input
                className={input}
                value={draft.role}
                onChange={(e) => setDraft({ ...draft, role: e.target.value })}
              />
            </label>
            <label className="block space-y-1 text-xs text-[var(--pb-text-muted)]">
              {t("refactor.tier")}
              <select
                className={input}
                value={draft.tier ?? "standard"}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    tier: e.target.value as WorkerConfig["tier"],
                  })
                }
              >
                {["fast", "standard", "heavy"].map((x) => (
                  <option key={x}>{x}</option>
                ))}
              </select>
            </label>
            <label className="block space-y-1 text-xs text-[var(--pb-text-muted)]">
              {t("refactor.fallback")}
              <select
                className={input}
                value={draft.fallback_worker_id ?? ""}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    fallback_worker_id: e.target.value || null,
                  })
                }
              >
                <option value="">—</option>
                {workers
                  .filter((w) => w.id !== draft.id)
                  .map((w) => (
                    <option key={w.id} value={w.id}>
                      {w.display_name}
                    </option>
                  ))}
              </select>
            </label>
            <label className="block space-y-1 text-xs text-[var(--pb-text-muted)]">
              {t("refactor.verifyCommand")}
              <input
                className={input}
                value={draft.verify_cmd ?? ""}
                onChange={(e) =>
                  setDraft({ ...draft, verify_cmd: e.target.value || null })
                }
              />
            </label>
            {openaiRunner && (
              <select
                aria-label="Model"
                className={input}
                value={openaiRunner.model}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    runner: { ...openaiRunner, model: e.target.value },
                  })
                }
              >
                {(
                  detected?.local_servers.find((s) => s.id === draft.id)
                    ?.models ?? [openaiRunner.model]
                ).map((m) => (
                  <option key={m}>{m}</option>
                ))}
              </select>
            )}
            <label className="flex items-center gap-2 text-xs text-[var(--pb-text-muted)]">
              <input
                type="checkbox"
                checked={draft.enabled}
                onChange={(e) =>
                  setDraft({ ...draft, enabled: e.target.checked })
                }
              />
              {t("common.enabled")}
            </label>
            <button
              disabled={busy}
              className="rounded-md bg-[var(--pb-accent-soft)] px-3 py-2 text-xs text-[var(--pb-accent)] disabled:opacity-50"
            >
              {t("common.save")}
            </button>
          </form>
        )}
        {error && (
          <p role="alert" className="mt-2 text-xs text-[var(--pb-danger)]">
            {error}
          </p>
        )}
      </section>
    </div>
  );
}

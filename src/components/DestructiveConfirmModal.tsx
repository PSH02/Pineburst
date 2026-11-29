import { useEffect } from "react";
import { AlertTriangle, Folder, ShieldAlert, Terminal, X } from "lucide-react";
import { useTranslation } from "../i18n";
import { findMatchedDestructivePattern } from "../store/useHubStore";
import type { RunCommandRequest } from "../types/pineburst";

interface DestructiveConfirmModalProps {
  pendingRequest: RunCommandRequest | null;
  workspaceRoot?: string;
  extraPatterns?: string[];
  onCancel: () => void;
  onConfirm: (req: RunCommandRequest) => void;
}

export function DestructiveConfirmModal({
  pendingRequest,
  workspaceRoot,
  extraPatterns = [],
  onCancel,
  onConfirm,
}: DestructiveConfirmModalProps) {
  const { t } = useTranslation();

  useEffect(() => {
    if (!pendingRequest) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        onCancel();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [pendingRequest, onCancel]);

  if (!pendingRequest) return null;

  const matchedPattern = findMatchedDestructivePattern(
    pendingRequest.command,
    extraPatterns,
  );
  const workingDir =
    pendingRequest.cwd || workspaceRoot || "(workspace root)";

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-4 backdrop-blur-xs dark:bg-black/70"
      role="dialog"
      aria-modal="true"
      aria-labelledby="destructive-modal-title"
    >
      <div className="w-full max-w-lg overflow-hidden rounded-2xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] shadow-[var(--pb-shadow-lg)]">
        {/* Restrained Header */}
        <div className="flex items-center justify-between border-b border-[var(--pb-border)] px-5 py-4">
          <div className="flex items-center gap-3">
            <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-xl bg-[var(--pb-danger-soft)] text-[var(--pb-danger)]">
              <ShieldAlert className="h-4 w-4" />
            </div>
            <div>
              <h2
                id="destructive-modal-title"
                className="text-sm font-semibold tracking-[-0.01em] text-[var(--pb-text)]"
              >
                {t("stream.confirmDestructiveTitle")}
              </h2>
              <p className="text-xs text-[var(--pb-text-muted)]">
                {t("stream.confirmDestructiveBody")}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onCancel}
            className="rounded-lg p-1 text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
            aria-label={t("common.close")}
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-3.5 p-5">
          <div className="flex items-start gap-2.5 rounded-xl border border-[var(--pb-warning)]/25 bg-[var(--pb-warning-soft)] px-3 py-2.5 text-xs text-[var(--pb-text)]">
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-[var(--pb-warning)]" />
            <div className="space-y-1.5">
              <p className="leading-relaxed text-[var(--pb-text)]">
                {t("stream.confirmDestructiveBody")}
              </p>
              {matchedPattern && (
                <div className="inline-flex items-center gap-1.5 rounded-md border border-[var(--pb-border)] bg-[var(--pb-elevated)] px-1.5 py-0.5 font-mono text-[11px] text-[var(--pb-warning)]">
                  {matchedPattern}
                </div>
              )}
            </div>
          </div>

          {pendingRequest.label && (
            <div className="text-xs text-[var(--pb-text-muted)]">
              <span className="font-medium text-[var(--pb-text)]">
                {pendingRequest.label}
              </span>
            </div>
          )}

          <div>
            <div className="mb-1.5 flex items-center gap-1.5 text-[11px] font-medium uppercase tracking-[0.05em] text-[var(--pb-text-muted)]">
              <Terminal className="h-3.5 w-3.5 text-[var(--pb-danger)]" />
              <span>Command</span>
            </div>
            <pre className="max-h-36 overflow-auto rounded-xl border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-3 font-mono text-xs leading-relaxed text-[var(--pb-text)]">
              {pendingRequest.command}
            </pre>
          </div>

          <div>
            <div className="mb-1.5 flex items-center gap-1.5 text-[11px] font-medium uppercase tracking-[0.05em] text-[var(--pb-text-muted)]">
              <Folder className="h-3.5 w-3.5 text-[var(--pb-text-faint)]" />
              <span>CWD</span>
            </div>
            <div className="truncate rounded-xl border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-2.5 py-1.5 font-mono text-[11.5px] text-[var(--pb-text-muted)]">
              {workingDir}
            </div>
          </div>
        </div>

        <div className="flex items-center justify-end gap-2 border-t border-[var(--pb-border)] bg-[var(--pb-surface)] px-5 py-3.5">
          <button
            type="button"
            onClick={onCancel}
            className="rounded-xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-3 py-1.5 text-xs font-medium text-[var(--pb-text)] transition-all hover:bg-[var(--pb-hover)] active:scale-95"
          >
            {t("common.cancel")}
          </button>
          <button
            type="button"
            onClick={() => onConfirm({ ...pendingRequest, confirmed: true })}
            className="inline-flex items-center gap-1.5 rounded-xl bg-[var(--pb-danger-bg)] px-3.5 py-1.5 text-xs font-semibold text-white transition-all hover:opacity-90 active:scale-95"
          >
            <ShieldAlert className="h-3.5 w-3.5" />
            <span>{t("common.confirm")}</span>
          </button>
        </div>
      </div>
    </div>
  );
}

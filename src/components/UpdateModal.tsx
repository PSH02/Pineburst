import { useEffect, useState } from "react";
import {
  AlertCircle,
  CheckCircle2,
  Download,
  Loader2,
  RefreshCw,
  Sparkles,
  X,
} from "lucide-react";
import { useTranslation } from "../i18n";
import { checkForUpdates, installUpdate, isTauri } from "../lib/api";
import type { UpdateStatusPayload } from "../types/pineburst";

const ENDPOINT_STORAGE_KEY = "pineburst.updater.endpoint";

export function getSavedUpdateEndpoint(): string {
  try {
    return window.localStorage.getItem(ENDPOINT_STORAGE_KEY) ?? "";
  } catch {
    return "";
  }
}

interface UpdateModalProps {
  open: boolean;
  status: UpdateStatusPayload | null;
  onStatusChange: (next: UpdateStatusPayload) => void;
  onClose: () => void;
}

export function UpdateModal({
  open,
  status,
  onStatusChange,
  onClose,
}: UpdateModalProps) {
  const { t } = useTranslation();
  const [endpointOverride, setEndpointOverride] = useState(getSavedUpdateEndpoint);
  const [localError, setLocalError] = useState<string | null>(null);
  const desktopMode = isTauri();

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, onClose]);

  if (!open) return null;

  const phase = status?.status ?? "idle";
  const currentVersion = status?.current_version ?? "0.1.0";
  const defaultEndpoint =
    status?.default_endpoint ??
    "https://github.com/PSH02/Pineburst/releases/latest/download/latest.json";
  const errorText = localError ?? status?.error ?? null;

  const progressPercent =
    phase === "downloading" &&
    status?.total_bytes &&
    status.total_bytes > 0
      ? Math.min(
          100,
          Math.round((status.downloaded_bytes / status.total_bytes) * 100),
        )
      : null;

  const saveEndpoint = (value: string) => {
    setEndpointOverride(value);
    try {
      if (value.trim()) {
        window.localStorage.setItem(ENDPOINT_STORAGE_KEY, value.trim());
      } else {
        window.localStorage.removeItem(ENDPOINT_STORAGE_KEY);
      }
    } catch {
      // ignore storage errors
    }
  };

  const handleCheck = async () => {
    setLocalError(null);
    try {
      const next = await checkForUpdates(endpointOverride);
      if (next) {
        onStatusChange(next);
      }
    } catch (err) {
      setLocalError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleInstall = async () => {
    setLocalError(null);
    try {
      await installUpdate(endpointOverride);
    } catch (err) {
      setLocalError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4 backdrop-blur-xs"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="w-full max-w-md rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-5 shadow-2xl">
        <div className="mb-4 flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Sparkles className="h-4 w-4 text-[var(--pb-accent)]" />
            <h2 className="text-sm font-semibold text-[var(--pb-text)]">
              {t("updater.title")}
            </h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="inline-flex h-7 w-7 items-center justify-center rounded-md text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
            aria-label={t("common.close")}
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-4">
          <div className="flex items-center justify-between rounded-lg border border-[var(--pb-border)] bg-[var(--pb-bg)] px-3 py-2.5">
            <span className="text-xs text-[var(--pb-text-muted)]">
              {t("updater.currentVersion")}
            </span>
            <span className="font-mono text-xs font-semibold text-[var(--pb-text)]">
              v{currentVersion}
            </span>
          </div>

          {!desktopMode ? (
            <div className="rounded-lg border border-[var(--pb-border)] bg-[var(--pb-bg)] p-3 text-xs text-[var(--pb-text-muted)]">
              {t("updater.desktopOnly")}
            </div>
          ) : (
            <>
              <div className="space-y-1.5">
                <label className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                  {t("updater.endpointLabel")}
                </label>
                <input
                  type="url"
                  value={endpointOverride}
                  onChange={(e) => saveEndpoint(e.target.value)}
                  placeholder={defaultEndpoint}
                  className="w-full rounded-md border border-[var(--pb-border)] bg-[var(--pb-bg)] px-2.5 py-1.5 font-mono text-[11px] text-[var(--pb-text)] placeholder:text-[var(--pb-text-muted)]/60 focus:border-[var(--pb-accent)] focus:outline-none"
                />
              </div>

              {phase === "available" && status?.available_version && (
                <div className="space-y-2 rounded-lg border border-[var(--pb-accent)]/40 bg-[var(--pb-accent)]/10 p-3">
                  <div className="flex items-center justify-between">
                    <span className="text-xs font-semibold text-[var(--pb-text)]">
                      {t("updater.available", {
                        version: status.available_version,
                      })}
                    </span>
                    {status.date && (
                      <span className="font-mono text-[10px] text-[var(--pb-text-muted)]">
                        {status.date.slice(0, 10)}
                      </span>
                    )}
                  </div>
                  {status.body && (
                    <div className="max-h-32 overflow-y-auto whitespace-pre-wrap rounded border border-[var(--pb-border)]/60 bg-[var(--pb-bg)] p-2 text-[11px] text-[var(--pb-text-muted)]">
                      {status.body}
                    </div>
                  )}
                </div>
              )}

              {phase === "up_to_date" && (
                <div className="flex items-center gap-2 rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-400">
                  <CheckCircle2 className="h-4 w-4 shrink-0" />
                  <span>{t("updater.upToDate")}</span>
                </div>
              )}

              {(phase === "downloading" || phase === "ready") && (
                <div className="space-y-2 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-bg)] p-3">
                  <div className="flex items-center justify-between text-xs text-[var(--pb-text)]">
                    <span className="flex items-center gap-1.5">
                      <Loader2 className="h-3.5 w-3.5 animate-spin text-[var(--pb-accent)]" />
                      {phase === "ready"
                        ? t("updater.ready")
                        : t("updater.downloading")}
                    </span>
                    {progressPercent !== null && (
                      <span className="font-mono text-[11px] tabular-nums text-[var(--pb-text-muted)]">
                        {progressPercent}%
                      </span>
                    )}
                  </div>
                  <div className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--pb-border)]">
                    <div
                      className="h-full bg-[var(--pb-accent)] transition-all duration-150"
                      style={{
                        width: `${phase === "ready" ? 100 : (progressPercent ?? 35)}%`,
                      }}
                    />
                  </div>
                </div>
              )}

              {errorText && (
                <div className="flex items-start gap-2 rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-[11px] text-red-400">
                  <AlertCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                  <span className="break-all">{errorText}</span>
                </div>
              )}

              <div className="flex items-center justify-end gap-2 pt-1">
                <button
                  type="button"
                  disabled={
                    phase === "checking" ||
                    phase === "downloading" ||
                    phase === "ready"
                  }
                  onClick={() => void handleCheck()}
                  className="inline-flex h-8 items-center gap-1.5 rounded-md border border-[var(--pb-border)] bg-[var(--pb-bg)] px-3 text-xs font-medium text-[var(--pb-text)] transition-colors hover:bg-[var(--pb-hover)] disabled:opacity-50"
                >
                  {phase === "checking" ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <RefreshCw className="h-3.5 w-3.5" />
                  )}
                  <span>
                    {phase === "checking"
                      ? t("updater.checking")
                      : t("updater.checkNow")}
                  </span>
                </button>

                {phase === "available" && (
                  <button
                    type="button"
                    onClick={() => void handleInstall()}
                    className="inline-flex h-8 items-center gap-1.5 rounded-md bg-[var(--pb-accent)] px-3 text-xs font-semibold text-white transition-opacity hover:opacity-90"
                  >
                    <Download className="h-3.5 w-3.5" />
                    <span>{t("updater.installAndRestart")}</span>
                  </button>
                )}
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

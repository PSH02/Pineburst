import { useCallback, useEffect, useRef, useState } from "react";
import {
  ChevronDown,
  ChevronUp,
  Copy,
  RotateCcw,
  Square,
  Terminal,
  Trash2,
  X,
} from "lucide-react";
import { useTranslation } from "../i18n";
import type { StreamRun, StreamSource, StreamStatus } from "../types/pineburst";
import {
  copyToClipboardForAgent,
  formatStreamForAgent,
  isAgentCopyDefaultEnabled,
} from "../utils/agentCopy";

interface StreamDrawerProps {
  open: boolean;
  streams: StreamRun[];
  activeStreamId: string | null;
  commandError?: string | null;
  onToggleOpen: () => void;
  onSelectStream: (runId: string) => void;
  onCancelStream: (runId: string) => void;
  onRerunStream?: (run: StreamRun) => void;
  onClearFinished?: () => void;
  onDismissError?: () => void;
}

function StatusDot({
  status,
  label,
}: {
  status: StreamStatus;
  label: string;
}) {
  switch (status) {
    case "running":
      return (
        <span
          className="pine-pulse-dot h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--pb-accent)]"
          aria-label={label}
        />
      );
    case "success":
      return (
        <span
          className="h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--pb-accent)]"
          aria-label={label}
        />
      );
    case "failed":
      return (
        <span
          className="h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--pb-danger)]"
          aria-label={label}
        />
      );
    case "cancelled":
      return (
        <span
          className="h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--pb-text-faint)] opacity-60"
          aria-label={label}
        />
      );
  }
}

function chunkTextClass(stream: StreamSource): string {
  switch (stream) {
    case "stderr":
      return "text-[var(--pb-danger)]";
    case "system":
      return "text-[var(--pb-text-muted)]";
    case "stdout":
    default:
      return "text-[var(--pb-text)]";
  }
}

export function StreamDrawer({
  open,
  streams,
  activeStreamId,
  commandError,
  onToggleOpen,
  onSelectStream,
  onCancelStream,
  onRerunStream,
  onClearFinished,
  onDismissError,
}: StreamDrawerProps) {
  const { t } = useTranslation();
  const [height, setHeight] = useState(224);
  const [autoScroll, setAutoScroll] = useState(true);
  const drawerRef = useRef<HTMLElement | null>(null);
  const logContainerRef = useRef<HTMLDivElement | null>(null);
  const resizingRef = useRef<{ startY: number; startHeight: number } | null>(
    null,
  );

  const activeRun =
    streams.find((s) => s.run_id === activeStreamId) ?? streams[0] ?? null;

  const runningCount = streams.filter((s) => s.status === "running").length;
  const finishedCount = streams.length - runningCount;

  const isMac =
    typeof navigator !== "undefined" &&
    /Mac|iPhone|iPad/.test(navigator.platform);
  const copyShortcutHint = isMac ? "⌘⇧C" : "Ctrl+Shift+C";

  const statusLabel = (status: StreamStatus): string => {
    switch (status) {
      case "running":
        return t("stream.statusRunning");
      case "success":
        return t("stream.statusSuccess");
      case "failed":
        return t("stream.statusFailed");
      case "cancelled":
        return t("stream.statusCancelled");
    }
  };

  const getSelectedLogText = useCallback((): string => {
    const container = logContainerRef.current;
    if (!container || typeof window === "undefined") return "";
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || sel.rangeCount === 0) return "";
    const anchorInLog = sel.anchorNode && container.contains(sel.anchorNode);
    const focusInLog = sel.focusNode && container.contains(sel.focusNode);
    if (!anchorInLog && !focusInLog) return "";
    return sel.toString();
  }, []);

  const handleCopyForAgent = useCallback(
    async (selectionOnly = false) => {
      if (!activeRun) return false;
      const selectedText = getSelectedLogText();
      if (selectionOnly && !selectedText.trim()) return false;
      const output =
        selectedText.trim().length > 0
          ? selectedText
          : activeRun.chunks.map((c) => c.line).join("\n");
      const formatted = formatStreamForAgent({
        command: activeRun.command,
        exitCode: activeRun.exit_code,
        status: activeRun.status,
        output,
        cwd: activeRun.cwd,
      });
      const summary =
        selectedText.trim().length > 0
          ? `${activeRun.label} (selection)`
          : activeRun.label;
      return copyToClipboardForAgent(formatted, summary);
    },
    [activeRun, getSelectedLogText],
  );

  useEffect(() => {
    const onMouseMove = (e: MouseEvent) => {
      if (!resizingRef.current) return;
      const delta = resizingRef.current.startY - e.clientY;
      const next = Math.min(
        480,
        Math.max(140, resizingRef.current.startHeight + delta),
      );
      setHeight(next);
    };
    const onMouseUp = () => {
      resizingRef.current = null;
    };
    window.addEventListener("mousemove", onMouseMove);
    window.addEventListener("mouseup", onMouseUp);
    return () => {
      window.removeEventListener("mousemove", onMouseMove);
      window.removeEventListener("mouseup", onMouseUp);
    };
  }, []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.altKey) return;
      const target = event.target;
      if (
        target instanceof HTMLElement &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable)
      ) {
        return;
      }

      const selectedText = getSelectedLogText();
      const drawerFocused = Boolean(
        drawerRef.current &&
          document.activeElement &&
          drawerRef.current.contains(document.activeElement),
      );
      if (!drawerFocused && !selectedText.trim()) return;

      const key = event.key.toLowerCase();
      if (key === "c" && event.shiftKey && activeRun) {
        event.preventDefault();
        void handleCopyForAgent(false);
        return;
      }

      if (
        key === "c" &&
        !event.shiftKey &&
        selectedText.trim() &&
        isAgentCopyDefaultEnabled()
      ) {
        event.preventDefault();
        void handleCopyForAgent(true);
      }
    };

    const onAgentCopyEvent = (event: Event) => {
      if (!activeRun) return;
      const selectedText = getSelectedLogText();
      const drawerFocused = Boolean(
        drawerRef.current &&
          document.activeElement &&
          drawerRef.current.contains(document.activeElement),
      );
      if (!drawerFocused && !selectedText.trim()) return;
      event.preventDefault();
      void handleCopyForAgent(false);
    };

    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("pineburst:agent-copy", onAgentCopyEvent);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("pineburst:agent-copy", onAgentCopyEvent);
    };
  }, [activeRun, getSelectedLogText, handleCopyForAgent]);

  useEffect(() => {
    setAutoScroll(true);
  }, [activeRun?.run_id]);

  useEffect(() => {
    if (!open || !autoScroll || !logContainerRef.current) return;
    const el = logContainerRef.current;
    el.scrollTop = el.scrollHeight;
  }, [open, autoScroll, activeRun?.chunks.length, activeRun?.status]);

  const handleLogScroll = () => {
    const el = logContainerRef.current;
    if (!el) return;
    const nearBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 28;
    setAutoScroll(nearBottom);
  };

  return (
    <section
      ref={drawerRef}
      tabIndex={-1}
      style={open ? { height } : undefined}
      className={`relative flex shrink-0 flex-col border-t border-[var(--pb-border)] bg-[var(--pb-bg)] focus:outline-none ${
        open ? "" : "h-9"
      }`}
    >
      {/* Top resize handle when open */}
      {open && (
        <div
          onMouseDown={(e) => {
            resizingRef.current = { startY: e.clientY, startHeight: height };
          }}
          className="absolute -top-0.5 right-0 left-0 z-10 h-1.5 cursor-row-resize transition-colors hover:bg-[var(--pb-border-strong)]"
          title="Drag to resize Stream drawer"
        />
      )}

      {/* Tab & Control Header Bar */}
      <div className="flex h-9 shrink-0 items-center justify-between gap-2 border-b border-[var(--pb-border)] bg-[var(--pb-surface)] px-3">
        <div className="flex min-w-0 flex-1 items-center gap-2 overflow-x-auto">
          <button
            type="button"
            onClick={onToggleOpen}
            className="flex shrink-0 items-center gap-1.5 rounded-lg px-1.5 py-1 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
          >
            <Terminal className="h-3.5 w-3.5" />
            <span>{t("stream.title")}</span>
            <span className="font-mono text-[10.5px] font-normal tabular-nums text-[var(--pb-text-faint)]">
              {streams.length}
            </span>
            {runningCount > 0 && (
              <span className="inline-flex items-center gap-1 rounded-full bg-[var(--pb-accent-soft)] px-1.5 py-0.5 text-[10px] font-medium tabular-nums text-[var(--pb-accent)]">
                <span className="pine-pulse-dot h-1.5 w-1.5 rounded-full bg-[var(--pb-accent)]" />
                {runningCount}
              </span>
            )}
          </button>

          <div className="h-3.5 w-px shrink-0 bg-[var(--pb-border)]" />

          {/* Per-command tabs */}
          <div className="flex min-w-0 items-center gap-1 overflow-x-auto">
            {streams.map((run) => {
              const isSelected = activeRun?.run_id === run.run_id;
              return (
                <button
                  key={run.run_id}
                  type="button"
                  onClick={() => {
                    onSelectStream(run.run_id);
                    if (!open) onToggleOpen();
                  }}
                  title={run.command}
                  className={`inline-flex shrink-0 items-center gap-1.5 rounded-lg px-2 py-1 text-[11.5px] transition-all active:scale-95 ${
                    isSelected
                      ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] ring-1 ring-[var(--pb-border-strong)] shadow-[var(--pb-shadow-sm)]"
                      : "text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                  }`}
                >
                  <StatusDot
                    status={run.status}
                    label={statusLabel(run.status)}
                  />
                  <span className="max-w-[160px] truncate font-medium">
                    {run.label}
                  </span>
                  {run.exit_code !== null && (
                    <span
                      className={`font-mono text-[10.5px] tabular-nums ${
                        run.exit_code === 0
                          ? "text-[var(--pb-accent)]"
                          : "text-[var(--pb-danger)]"
                      }`}
                    >
                      {t("stream.exitCode", { code: run.exit_code })}
                    </span>
                  )}
                </button>
              );
            })}
          </div>
        </div>

        {/* Right Controls */}
        <div className="flex shrink-0 items-center gap-1">
          {activeRun && (
            <button
              type="button"
              onMouseDown={(e) => {
                // Keep log selection intact before reading window.getSelection().
                e.preventDefault();
              }}
              onClick={() => void handleCopyForAgent(false)}
              className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-elevated)] px-2 py-1 text-[11px] font-medium text-[var(--pb-text-muted)] shadow-[var(--pb-shadow-sm)] transition-all hover:border-[var(--pb-border-strong)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
              title={`${t("stream.copyOutput")} (${copyShortcutHint})`}
            >
              <Copy className="h-3 w-3" />
              <span>{t("copy.forAgent")}</span>
            </button>
          )}

          {activeRun && activeRun.status === "running" && (
            <button
              type="button"
              onClick={() => onCancelStream(activeRun.run_id)}
              className="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-[11px] font-medium text-[var(--pb-danger)] transition-all hover:bg-[var(--pb-danger-soft)] active:scale-95"
              title={t("common.cancel")}
            >
              <Square className="h-2.5 w-2.5 fill-current" />
              <span>{t("common.cancel")}</span>
            </button>
          )}

          {activeRun && onRerunStream && (
            <button
              type="button"
              onClick={() => onRerunStream(activeRun)}
              className="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-[11px] font-medium text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
              title={t("common.retry")}
            >
              <RotateCcw className="h-3 w-3" />
              <span>{t("common.retry")}</span>
            </button>
          )}

          {finishedCount > 0 && onClearFinished && (
            <button
              type="button"
              onClick={onClearFinished}
              className="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-[11px] font-medium text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
              title={t("stream.clearFinished")}
            >
              <Trash2 className="h-3 w-3" />
              <span>{t("stream.clearFinished")}</span>
            </button>
          )}

          <button
            type="button"
            onClick={onToggleOpen}
            className="rounded-lg p-1 text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
            title={open ? t("common.close") : t("stream.title")}
            aria-label={open ? t("common.close") : t("stream.title")}
          >
            {open ? (
              <ChevronDown className="h-3.5 w-3.5" />
            ) : (
              <ChevronUp className="h-3.5 w-3.5" />
            )}
          </button>
        </div>
      </div>

      {/* Body */}
      {open && (
        <div className="relative flex min-h-0 flex-1 flex-col bg-[var(--pb-bg)]">
          {commandError && (
            <div className="flex items-center justify-between border-b border-[var(--pb-danger)]/25 bg-[var(--pb-danger-soft)] px-3 py-1.5 text-xs text-[var(--pb-danger)]">
              <span className="truncate font-mono">{commandError}</span>
              {onDismissError && (
                <button
                  type="button"
                  onClick={onDismissError}
                  className="ml-2 rounded p-0.5 text-[var(--pb-danger)] opacity-80 transition-opacity hover:opacity-100"
                  aria-label={t("common.close")}
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              )}
            </div>
          )}

          {activeRun ? (
            <>
              <div className="flex items-center justify-between border-b border-[var(--pb-border)] bg-[var(--pb-surface)]/50 px-3 py-1 text-[11px] text-[var(--pb-text-muted)]">
                <span className="truncate font-mono text-[var(--pb-text)]">
                  <span className="text-[var(--pb-accent)]">$</span> {activeRun.command}
                </span>
                <span className="ml-3 shrink-0 font-mono text-[10.5px] text-[var(--pb-text-faint)]">
                  {activeRun.cwd ? `cwd: ${activeRun.cwd}` : "workspace root"}
                </span>
              </div>

              <div
                ref={logContainerRef}
                onScroll={handleLogScroll}
                className="flex-1 select-text overflow-auto p-3 font-mono text-xs leading-relaxed"
              >
                {activeRun.chunks.length === 0 ? (
                  <div className="text-[var(--pb-text-faint)]">
                    {activeRun.status === "running"
                      ? t("common.loading")
                      : "(No output produced)"}
                  </div>
                ) : (
                  activeRun.chunks.map((chunk, idx) => (
                    <div
                      key={`${chunk.run_id}-${idx}`}
                      className={`whitespace-pre-wrap break-all ${chunkTextClass(chunk.stream)}`}
                    >
                      {chunk.line}
                    </div>
                  ))
                )}
              </div>

              {!autoScroll && (
                <button
                  type="button"
                  onClick={() => {
                    setAutoScroll(true);
                    if (logContainerRef.current) {
                      logContainerRef.current.scrollTop =
                        logContainerRef.current.scrollHeight;
                    }
                  }}
                  className="absolute right-4 bottom-3 rounded-xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2.5 py-1 text-[11px] font-medium text-[var(--pb-text)] shadow-[var(--pb-shadow-md)] transition-all hover:bg-[var(--pb-hover)] active:scale-95"
                >
                  Jump to bottom
                </button>
              )}
            </>
          ) : (
            <div className="flex flex-1 items-center justify-center text-xs text-[var(--pb-text-faint)]">
              {t("stream.noRuns")}
            </div>
          )}
        </div>
      )}
    </section>
  );
}

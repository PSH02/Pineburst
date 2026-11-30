import {
  BookMarked,
  Check,
  ChevronLeft,
  ChevronRight,
  Copy,
  CornerDownRight,
  FileCode2,
  GitBranch,
  Loader2,
  Lock,
  Pin,
  Search,
  Send,
  Trash2,
  X,
} from "lucide-react";
import {
  Fragment,
  useEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { useTranslation } from "../i18n";
import type { JumpToLocationParams } from "../store/useHubStore";
import type {
  AskRequest,
  QaContext,
  QaEntry,
  WorkerView,
} from "../types/pineburst";
import { copyToClipboardForAgent, formatQaForAgent } from "../utils/agentCopy";
import {
  FruitAvatar,
  PineappleMascot,
  type FruitExpression,
} from "./FruitIcons";

interface AskPanelProps {
  qaHistory: QaEntry[];
  workers: WorkerView[];
  askContext: QaContext | null;
  askFocusNonce?: number;
  onClearContext: () => void;
  onAsk: (req: AskRequest) => Promise<QaEntry>;
  onPinQa: (id: string, pinned: boolean) => Promise<unknown> | void;
  onDeleteQa: (id: string) => Promise<unknown> | void;
  onJumpToLocation: (params: JumpToLocationParams) => void;
  onSaveAsResearch?: (qa: QaEntry) => Promise<void>;
}

const MODE_GUIDANCE = {
  how: "Explain the execution flow step by step, with file and line references.",
  why: "Explain the design intent, alternatives, and tradeoffs grounded in the code.",
  teach:
    "Teach the core changes in this diff, their effects, and the evidence that verifies them.",
};

export function displayQuestion(question: string): string {
  const guidance = Object.values(MODE_GUIDANCE).find((prefix) =>
    question.startsWith(prefix + "\n\n"),
  );
  const body = guidance ? question.slice(guidance.length).trim() : question;
  return body.startsWith("[Follow-up context]")
    ? body
        .slice(
          body.lastIndexOf("Follow-up question:") +
            "Follow-up question:".length,
        )
        .trim()
    : body;
}

export interface AnswerPathRef {
  label: string;
  path: string;
  start_line: number;
  end_line: number;
}

function pickDefaultAskWorker(workers: WorkerView[]): WorkerView | null {
  const ready = workers.filter(
    (w) => w.enabled && w.status !== "disabled" && w.status !== "exhausted",
  );
  if (ready.length === 0) return null;
  return (
    ready.find((w) => w.tier === "fast") ??
    ready.find((w) => !w.tier || w.tier === "standard") ??
    ready[0]
  );
}

function formatContextRef(ctx: QaContext): string {
  return ctx.end_line > ctx.start_line
    ? `@${ctx.path}:${ctx.start_line}-${ctx.end_line}`
    : `@${ctx.path}:${ctx.start_line}`;
}

function formatRelativeTime(isoTimestamp: string, nowMs: number): string {
  const parsed = Date.parse(isoTimestamp);
  if (Number.isNaN(parsed)) return "";
  const diffSec = Math.max(0, Math.floor((nowMs - parsed) / 1000));
  if (diffSec < 10) return "just now";
  if (diffSec < 60) return `${diffSec}s ago`;
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `${diffMin}m ago`;
  const diffHr = Math.floor(diffMin / 60);
  if (diffHr < 24) return `${diffHr}h ago`;
  return `${Math.floor(diffHr / 24)}d ago`;
}

function qaStatusToExpression(status: QaEntry["status"]): FruitExpression {
  switch (status) {
    case "streaming":
      return "running";
    case "failed":
      return "exhausted";
    case "done":
    default:
      return "verified";
  }
}

const PATH_REF_RE =
  /@((?:[a-zA-Z0-9_.-]+\/)+[a-zA-Z0-9_.-]+|[a-zA-Z0-9_-]+\.[a-zA-Z0-9]+)(?::(\d+)(?:-(\d+))?)?/g;

export function extractAnswerPathRefs(answer: string): AnswerPathRef[] {
  const refs: AnswerPathRef[] = [];
  const seen = new Set<string>();
  const re = new RegExp(PATH_REF_RE.source, "g");
  let match: RegExpExecArray | null;
  while ((match = re.exec(answer)) !== null) {
    const filePath = match[1];
    const startLine = match[2] ? Math.max(1, Number(match[2])) : 1;
    const endLine = match[3]
      ? Math.max(startLine, Number(match[3]))
      : startLine;
    const key = `${filePath}:${startLine}-${endLine}`;
    if (seen.has(key)) continue;
    seen.add(key);
    refs.push({
      label: match[0],
      path: filePath,
      start_line: startLine,
      end_line: endLine,
    });
  }
  return refs;
}

const INLINE_TOKEN_RE =
  /(`[^`]+`|\*\*[^*]+\*\*|@(?:(?:[a-zA-Z0-9_.-]+\/)+[a-zA-Z0-9_.-]+|[a-zA-Z0-9_-]+\.[a-zA-Z0-9]+)(?::\d+(?:-\d+)?)?)/g;

function renderInlineMarkdown(
  text: string,
  onJumpToLocation: (params: JumpToLocationParams) => void,
  keyPrefix: string,
): ReactNode[] {
  const parts = text.split(INLINE_TOKEN_RE);
  return parts.map((part, idx) => {
    const key = `${keyPrefix}-${idx}`;
    if (!part) return null;

    if (part.startsWith("`") && part.endsWith("`") && part.length >= 2) {
      return (
        <code
          key={key}
          className="rounded bg-[var(--pb-subtle)] px-1 py-0.5 font-mono text-[10.5px] text-[var(--pb-text)]"
        >
          {part.slice(1, -1)}
        </code>
      );
    }

    if (part.startsWith("**") && part.endsWith("**") && part.length >= 4) {
      return (
        <strong key={key} className="font-semibold text-[var(--pb-text)]">
          {part.slice(2, -2)}
        </strong>
      );
    }

    if (part.startsWith("@")) {
      PATH_REF_RE.lastIndex = 0;
      const match = PATH_REF_RE.exec(part);
      if (match) {
        const filePath = match[1];
        const startLine = match[2] ? Math.max(1, Number(match[2])) : 1;
        const endLine = match[3]
          ? Math.max(startLine, Number(match[3]))
          : startLine;
        return (
          <button
            key={key}
            type="button"
            onClick={() =>
              onJumpToLocation({
                path: filePath,
                start_line: startLine,
                end_line: endLine,
              })
            }
            title={`${filePath}:${startLine}${endLine > startLine ? `-${endLine}` : ""}`}
            className="mx-0.5 inline-flex items-center gap-0.5 rounded border border-[var(--pb-accent)]/30 bg-[var(--pb-accent-soft)] px-1 py-0.2 font-mono text-[10.5px] font-medium text-[var(--pb-accent)] transition-transform hover:brightness-110 active:scale-95"
          >
            {part}
          </button>
        );
      }
    }

    return <Fragment key={key}>{part}</Fragment>;
  });
}

function renderMarkdownAnswer(
  answer: string,
  onJumpToLocation: (params: JumpToLocationParams) => void,
): ReactNode {
  const segments = answer.split(/(```[\s\S]*?```)/g);
  return segments.map((segment, segIdx) => {
    if (!segment) return null;
    if (segment.startsWith("```") && segment.endsWith("```")) {
      const inner = segment.slice(3, -3);
      const newlineIdx = inner.indexOf("\n");
      const lang = newlineIdx >= 0 ? inner.slice(0, newlineIdx).trim() : "";
      const code = newlineIdx >= 0 ? inner.slice(newlineIdx + 1) : inner;
      return (
        <pre
          key={`code-${segIdx}`}
          className="my-1.5 overflow-x-auto rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-2 font-mono text-[10.5px] leading-relaxed text-[var(--pb-text)]"
        >
          {lang && (
            <div className="mb-1 text-[9.5px] uppercase tracking-wider text-[var(--pb-text-faint)]">
              {lang}
            </div>
          )}
          <code>{code.replace(/\n$/, "")}</code>
        </pre>
      );
    }

    const lines = segment.split("\n");
    return (
      <div key={`txt-${segIdx}`} className="space-y-1">
        {lines.map((line, lineIdx) => {
          const trimmed = line.trim();
          if (!trimmed) {
            return <div key={`sp-${lineIdx}`} className="h-1" />;
          }
          if (/^#{1,3}\s+/.test(trimmed)) {
            const headingText = trimmed.replace(/^#{1,3}\s+/, "");
            return (
              <div
                key={`h-${lineIdx}`}
                className="pt-0.5 text-[11.5px] font-semibold text-[var(--pb-text)]"
              >
                {renderInlineMarkdown(
                  headingText,
                  onJumpToLocation,
                  `h-${segIdx}-${lineIdx}`,
                )}
              </div>
            );
          }
          if (/^[-*]\s+/.test(trimmed)) {
            const bulletText = trimmed.replace(/^[-*]\s+/, "");
            return (
              <div
                key={`li-${lineIdx}`}
                className="flex items-start gap-1.5 pl-1"
              >
                <span className="mt-1.5 h-1 w-1 shrink-0 rounded-full bg-[var(--pb-text-faint)]" />
                <span className="min-w-0 flex-1 break-words">
                  {renderInlineMarkdown(
                    bulletText,
                    onJumpToLocation,
                    `li-${segIdx}-${lineIdx}`,
                  )}
                </span>
              </div>
            );
          }
          return (
            <p key={`p-${lineIdx}`} className="break-words">
              {renderInlineMarkdown(
                line,
                onJumpToLocation,
                `p-${segIdx}-${lineIdx}`,
              )}
            </p>
          );
        })}
      </div>
    );
  });
}

export function AskPanel({
  qaHistory,
  workers,
  askContext,
  askFocusNonce = 0,
  onClearContext,
  onAsk,
  onPinQa,
  onDeleteQa,
  onJumpToLocation,
  onSaveAsResearch,
}: AskPanelProps) {
  const { t, locale } = useTranslation();
  const [question, setQuestion] = useState("");
  const [selectedWorkerId, setSelectedWorkerId] = useState<string>("");
  const [searchQuery, setSearchQuery] = useState("");
  const [pinnedOnly, setPinnedOnly] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [busyEntryId, setBusyEntryId] = useState<string | null>(null);
  const [mode, setMode] = useState<"how" | "why" | "teach">("how");
  const [followUpTarget, setFollowUpTarget] = useState<QaEntry | null>(null);
  const [stepIndexByQaId, setStepIndexByQaId] = useState<
    Record<string, number>
  >({});
  const [savingNoteId, setSavingNoteId] = useState<string | null>(null);
  const [savedNoteIds, setSavedNoteIds] = useState<Set<string>>(
    () => new Set(),
  );
  const [nowMs, setNowMs] = useState(() => Date.now());
  const inputRef = useRef<HTMLTextAreaElement | null>(null);

  useEffect(() => {
    if (askContext?.mode) setMode(askContext.mode);
    if (askContext?.prompt) setQuestion(askContext.prompt);
  }, [askContext]);

  const defaultWorker = useMemo(() => pickDefaultAskWorker(workers), [workers]);

  useEffect(() => {
    const id = window.setInterval(() => setNowMs(Date.now()), 15_000);
    return () => window.clearInterval(id);
  }, []);

  useEffect(() => {
    if (askFocusNonce > 0) {
      inputRef.current?.focus();
    }
  }, [askFocusNonce]);

  const effectiveWorkerId = selectedWorkerId || defaultWorker?.id || "";
  const hasStreaming = qaHistory.some((q) => q.status === "streaming");

  const filteredHistory = useMemo(() => {
    const needle = searchQuery.trim().toLowerCase();
    return [...qaHistory]
      .filter((entry) => {
        if (pinnedOnly && !entry.pinned) return false;
        if (!needle) return true;
        return (
          entry.question.toLowerCase().includes(needle) ||
          entry.answer.toLowerCase().includes(needle) ||
          (entry.context?.path.toLowerCase().includes(needle) ?? false) ||
          (entry.responder_name?.toLowerCase().includes(needle) ?? false) ||
          entry.responder.toLowerCase().includes(needle)
        );
      })
      .sort((a, b) => {
        if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
        const timeA = Date.parse(a.created_at);
        const timeB = Date.parse(b.created_at);
        if (!Number.isNaN(timeA) && !Number.isNaN(timeB) && timeB !== timeA) {
          return timeB - timeA;
        }
        return b.created_at.localeCompare(a.created_at);
      });
  }, [qaHistory, searchQuery, pinnedOnly]);

  const submitAsk = async () => {
    const trimmed = question.trim();
    if (!trimmed || submitting) return;
    if (!effectiveWorkerId) {
      setSubmitError(t("ask.noResponderError"));
      return;
    }

    setSubmitting(true);
    setSubmitError(null);
    try {
      let finalQuestion = trimmed;
      if (followUpTarget) {
        const trimmedAnswer =
          followUpTarget.answer.length > 1200
            ? `${followUpTarget.answer.slice(0, 1200)}…`
            : followUpTarget.answer;
        finalQuestion = [
          "[Follow-up context]",
          `Previous question: ${displayQuestion(followUpTarget.question)}`,
          trimmedAnswer ? `Previous answer:\n${trimmedAnswer}` : "",
          "",
          `Follow-up question: ${trimmed}`,
        ]
          .filter(Boolean)
          .join("\n");
      }
      await onAsk({
        question: `${MODE_GUIDANCE[mode]}\n\n${finalQuestion}`,
        worker_id: effectiveWorkerId,
        context: followUpTarget?.context ?? askContext ?? null,
        language: locale,
      });
      setQuestion("");
      setFollowUpTarget(null);
    } catch (err: unknown) {
      setSubmitError(err instanceof Error ? err.message : String(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    void submitAsk();
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      void submitAsk();
    }
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col bg-[var(--pb-surface)]">
      {/* Top Bar: Read-Only Badge + Standby Worker Selector */}
      <div className="space-y-2 border-b border-[var(--pb-border)] p-2.5">
        <div className="flex items-center justify-between gap-2">
          <span className="inline-flex items-center gap-1 rounded-full border border-[var(--pb-accent)]/25 bg-[var(--pb-accent-soft)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-accent)]">
            <Lock className="h-2.5 w-2.5 shrink-0" />
            <span>{t("ask.readOnlyBadge")}</span>
          </span>

          <div className="flex min-w-0 items-center gap-1.5">
            <span className="shrink-0 text-[10.5px] text-[var(--pb-text-faint)]">
              {t("ask.responder")}
            </span>
            <select
              value={selectedWorkerId}
              onChange={(e) => setSelectedWorkerId(e.target.value)}
              aria-label={t("ask.responder")}
              className="h-6 min-w-0 max-w-[140px] truncate rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 text-[11px] text-[var(--pb-text)] focus:border-[var(--pb-border-strong)] focus:outline-none"
            >
              <option value="">
                {t("ask.autoResponder")}
                {defaultWorker ? ` · ${defaultWorker.display_name}` : ""}
              </option>
              {workers.map((w) => {
                const unavailable =
                  !w.enabled ||
                  w.status === "disabled" ||
                  w.status === "exhausted";
                return (
                  <option key={w.id} value={w.id} disabled={unavailable}>
                    {w.display_name} ({w.tier ?? "standard"})
                  </option>
                );
              })}
            </select>
          </div>
        </div>

        {/* Removable Attached Code Context Pill */}
        {askContext && (
          <div className="flex items-center justify-between gap-1.5 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-elevated)] px-2 py-1 text-[10.5px]">
            <button
              type="button"
              onClick={() =>
                onJumpToLocation({
                  path: askContext.path,
                  start_line: askContext.start_line,
                  end_line: askContext.end_line,
                  branch_name: askContext.branch ?? null,
                })
              }
              className="flex min-w-0 items-center gap-1.5 text-left text-[var(--pb-text)] hover:underline"
              title={t("ask.includeSelection", {
                ref: formatContextRef(askContext),
              })}
            >
              <FileCode2 className="h-3 w-3 shrink-0 text-[var(--pb-accent)]" />
              <span className="truncate font-mono">
                {formatContextRef(askContext)}
              </span>
              {askContext.branch && (
                <span className="inline-flex shrink-0 items-center gap-0.5 rounded bg-[var(--pb-subtle)] px-1 py-0.2 font-mono text-[9.5px] text-[var(--pb-text-muted)]">
                  <GitBranch className="h-2.5 w-2.5" />
                  {askContext.branch}
                </span>
              )}
            </button>
            <button
              type="button"
              onClick={onClearContext}
              aria-label={t("common.close")}
              className="shrink-0 rounded p-0.5 text-[var(--pb-text-faint)] transition-colors hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
            >
              <X className="h-3 w-3" />
            </button>
          </div>
        )}

        {/* Removable Follow-up Target Chip */}
        {followUpTarget && (
          <div className="flex items-center justify-between gap-1.5 rounded-lg border border-[var(--pb-accent)]/35 bg-[var(--pb-accent-soft)] px-2 py-1 text-[10.5px] text-[var(--pb-accent)]">
            <span className="flex min-w-0 items-center gap-1.5">
              <CornerDownRight className="h-3 w-3 shrink-0" />
              <span className="truncate font-medium">
                {t("ask.replyingTo", {
                  summary:
                    displayQuestion(followUpTarget.question).length > 48
                      ? `${displayQuestion(followUpTarget.question).slice(0, 48)}…`
                      : displayQuestion(followUpTarget.question),
                })}
              </span>
            </span>
            <button
              type="button"
              onClick={() => setFollowUpTarget(null)}
              aria-label={t("common.close")}
              className="shrink-0 rounded p-0.5 text-[var(--pb-accent)]/80 transition-colors hover:bg-[var(--pb-accent)]/15 hover:text-[var(--pb-accent)]"
            >
              <X className="h-3 w-3" />
            </button>
          </div>
        )}

        <div className="flex gap-1" role="group" aria-label="Question mode">
          {(["how", "why", "teach"] as const).map((m) => (
            <button
              key={m}
              type="button"
              title={t(`refactor.${m}`)}
              aria-pressed={mode === m}
              onClick={() => setMode(m)}
              className={`rounded-md px-2 py-1 text-[11px] ${mode === m ? "bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]" : "text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)]"}`}
            >
              {m[0].toUpperCase() + m.slice(1)}
            </button>
          ))}
        </div>
        {/* Question Form */}
        <form onSubmit={handleSubmit} className="space-y-1.5">
          <div className="flex items-end gap-1.5">
            <textarea
              ref={inputRef}
              rows={2}
              value={question}
              onChange={(e) => setQuestion(e.target.value)}
              onKeyDown={handleKeyDown}
              placeholder={t("ask.placeholder")}
              className="min-h-[46px] flex-1 resize-none rounded-xl border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-2.5 py-1.5 text-[12px] text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-border-strong)] focus:bg-[var(--pb-elevated)] focus:outline-none"
            />
            <button
              type="submit"
              disabled={!question.trim() || submitting}
              title={t("ask.send")}
              className="inline-flex h-8 shrink-0 items-center justify-center gap-1 rounded-xl bg-[var(--pb-primary-bg)] px-2.5 text-[11.5px] font-medium text-[var(--pb-primary-text)] transition-transform hover:bg-[var(--pb-primary-hover)] active:scale-95 disabled:cursor-not-allowed disabled:opacity-40"
            >
              {submitting || hasStreaming ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Send className="h-3.5 w-3.5" />
              )}
            </button>
          </div>

          {!effectiveWorkerId && workers.length === 0 && (
            <p className="text-[10.5px] text-[var(--pb-text-faint)]">
              {t("ask.noResponderError")}
            </p>
          )}
          {submitError && (
            <p className="text-[10.5px] text-[var(--pb-danger)]">
              {submitError}
            </p>
          )}
        </form>
      </div>

      {/* History Header + Search */}
      <div className="space-y-1.5 border-b border-[var(--pb-border)] px-2.5 py-2">
        <div className="flex items-center justify-between gap-2">
          <span className="text-[10.5px] font-semibold uppercase tracking-[0.06em] text-[var(--pb-text-muted)]">
            {t("ask.historyTitle")}
          </span>
          <button
            type="button"
            onClick={() => setPinnedOnly((v) => !v)}
            className={`inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[10.5px] font-medium transition-colors ${
              pinnedOnly
                ? "bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]"
                : "text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
            }`}
          >
            <Pin className="h-2.5 w-2.5" />
            <span>{t("ask.pinnedOnly")}</span>
          </button>
        </div>

        <div className="relative flex items-center">
          <Search className="pointer-events-none absolute left-2 h-3 w-3 text-[var(--pb-text-faint)]" />
          <input
            type="text"
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            placeholder={t("ask.searchHistory")}
            className="h-6 w-full rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] pr-2 pl-6 text-[11px] text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-border-strong)] focus:bg-[var(--pb-elevated)] focus:outline-none"
          />
        </div>
      </div>

      {/* Q&A History List */}
      <div className="flex-1 overflow-y-auto divide-y divide-[var(--pb-border)] select-text">
        {filteredHistory.length === 0 ? (
          <div className="flex flex-col items-center px-4 py-8 text-center">
            <PineappleMascot
              expression={hasStreaming ? "running" : "standby"}
              size={44}
              className="mb-2.5"
            />
            <p className="text-[12px] font-medium text-[var(--pb-text)]">
              {t("ask.emptyTitle")}
            </p>
            <p className="mt-1 max-w-[220px] text-[11px] leading-relaxed text-[var(--pb-text-faint)]">
              {t("ask.emptyHint")}
            </p>
          </div>
        ) : (
          filteredHistory.map((qa) => {
            const responderName = qa.responder_name?.trim() || qa.responder;
            const expression = qaStatusToExpression(qa.status);
            const isBusy = busyEntryId === qa.id;
            const answerRefs = qa.answer
              ? extractAnswerPathRefs(qa.answer)
              : [];
            const rawStepIdx = stepIndexByQaId[qa.id] ?? 0;
            const currentStepIdx =
              answerRefs.length > 0
                ? Math.min(Math.max(0, rawStepIdx), answerRefs.length - 1)
                : 0;
            const currentRef = answerRefs[currentStepIdx] ?? null;
            const isSavedNote = savedNoteIds.has(qa.id);
            const isSavingNote = savingNoteId === qa.id;

            const jumpToStep = (nextIdx: number) => {
              if (answerRefs.length === 0) return;
              const wrapped =
                ((nextIdx % answerRefs.length) + answerRefs.length) %
                answerRefs.length;
              setStepIndexByQaId((prev) => ({ ...prev, [qa.id]: wrapped }));
              const ref = answerRefs[wrapped];
              onJumpToLocation({
                path: ref.path,
                start_line: ref.start_line,
                end_line: ref.end_line,
              });
            };

            return (
              <article
                key={qa.id}
                className="space-y-1.5 px-3 py-2.5 transition-colors hover:bg-[var(--pb-hover)]/35"
              >
                <div className="flex items-center justify-between gap-1.5">
                  <div className="flex min-w-0 items-center gap-1.5">
                    <FruitAvatar
                      fruit={qa.responder_avatar}
                      agentId={qa.responder}
                      expression={expression}
                      size={18}
                      className="shrink-0"
                    />
                    <span className="truncate text-[11.5px] font-semibold text-[var(--pb-text)]">
                      {responderName}
                    </span>
                    {qa.pinned && (
                      <Pin className="h-3 w-3 shrink-0 text-[var(--pb-accent)]" />
                    )}
                    {qa.status === "streaming" && (
                      <span className="inline-flex items-center gap-1 rounded bg-[var(--pb-accent-soft)] px-1.5 py-0.2 text-[10px] font-medium text-[var(--pb-accent)]">
                        <Loader2 className="h-2.5 w-2.5 animate-spin" />
                        {t("ask.asking")}
                      </span>
                    )}
                  </div>

                  <span
                    className="shrink-0 text-[10px] tabular-nums text-[var(--pb-text-faint)]"
                    title={qa.created_at}
                  >
                    {formatRelativeTime(qa.created_at, nowMs)}
                  </span>
                </div>

                <p className="pl-[24px] text-[12px] font-medium leading-snug text-[var(--pb-text)]">
                  {displayQuestion(qa.question)}
                </p>

                {qa.context && (
                  <div className="pl-[24px]">
                    <button
                      type="button"
                      onClick={() =>
                        onJumpToLocation({
                          path: qa.context!.path,
                          start_line: qa.context!.start_line,
                          end_line: qa.context!.end_line,
                          branch_name: qa.context!.branch ?? null,
                        })
                      }
                      className="inline-flex max-w-full items-center gap-1 rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)] transition-colors hover:border-[var(--pb-border-strong)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                    >
                      <FileCode2 className="h-2.5 w-2.5 shrink-0 text-[var(--pb-text-faint)]" />
                      <span className="truncate">
                        {formatContextRef(qa.context)}
                      </span>
                    </button>
                  </div>
                )}

                {qa.answer && (
                  <div className="pl-[24px] text-[11.5px] leading-relaxed text-[var(--pb-text-muted)]">
                    {renderMarkdownAnswer(qa.answer, onJumpToLocation)}
                  </div>
                )}

                {qa.error && (
                  <p className="pl-[24px] text-[10.5px] text-[var(--pb-danger)]">
                    {qa.error}
                  </p>
                )}

                {answerRefs.length >= 2 && currentRef && (
                  <div className="pl-[24px]">
                    <div className="flex items-center gap-1 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-elevated)] px-1.5 py-1 text-[10.5px]">
                      <button
                        type="button"
                        onClick={() => jumpToStep(currentStepIdx - 1)}
                        title={t("ask.stepPrev")}
                        aria-label={t("ask.stepPrev")}
                        className="rounded p-0.5 text-[var(--pb-text-muted)] transition-colors hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
                      >
                        <ChevronLeft className="h-3 w-3" />
                      </button>
                      <span className="shrink-0 rounded bg-[var(--pb-accent-soft)] px-1.5 py-0.2 font-mono text-[10px] font-semibold tabular-nums text-[var(--pb-accent)]">
                        {currentStepIdx + 1} / {answerRefs.length}
                      </span>
                      <button
                        type="button"
                        onClick={() => jumpToStep(currentStepIdx)}
                        title={`${currentRef.path}:${currentRef.start_line}${currentRef.end_line > currentRef.start_line ? `-${currentRef.end_line}` : ""}`}
                        className="min-w-0 flex-1 truncate text-left font-mono text-[10.5px] text-[var(--pb-text)] hover:text-[var(--pb-accent)] hover:underline"
                      >
                        {currentRef.label}
                      </button>
                      <button
                        type="button"
                        onClick={() => jumpToStep(currentStepIdx + 1)}
                        title={t("ask.stepNext")}
                        aria-label={t("ask.stepNext")}
                        className="rounded p-0.5 text-[var(--pb-text-muted)] transition-colors hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
                      >
                        <ChevronRight className="h-3 w-3" />
                      </button>
                    </div>
                  </div>
                )}

                <div className="flex flex-wrap items-center gap-1 pt-0.5 pl-[24px]">
                  <button
                    type="button"
                    disabled={isBusy}
                    onClick={() => {
                      setBusyEntryId(qa.id);
                      void Promise.resolve(onPinQa(qa.id, !qa.pinned)).finally(
                        () => setBusyEntryId(null),
                      );
                    }}
                    className={`inline-flex items-center gap-1 rounded-md border px-1.5 py-0.5 text-[10.5px] font-medium transition-transform active:scale-95 ${
                      qa.pinned
                        ? "border-[var(--pb-accent)]/30 bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]"
                        : "border-[var(--pb-border)] bg-[var(--pb-subtle)] text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                    }`}
                  >
                    <Pin className="h-2.5 w-2.5" />
                    <span>{qa.pinned ? t("ask.unpin") : t("ask.pin")}</span>
                  </button>

                  <button
                    type="button"
                    onClick={() => {
                      const target = qa.context
                        ? formatContextRef(qa.context)
                        : displayQuestion(qa.question).slice(0, 32);
                      void copyToClipboardForAgent(
                        formatQaForAgent(qa),
                        target,
                      );
                    }}
                    className="inline-flex items-center gap-1 rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 text-[10.5px] font-medium text-[var(--pb-text-muted)] transition-transform hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
                    title={t("ask.copyQa")}
                  >
                    <Copy className="h-2.5 w-2.5" />
                    <span>{t("copy.forAgent")}</span>
                  </button>

                  <button
                    type="button"
                    onClick={() => {
                      setFollowUpTarget(qa);
                      requestAnimationFrame(() => inputRef.current?.focus());
                    }}
                    className={`inline-flex items-center gap-1 rounded-md border px-1.5 py-0.5 text-[10.5px] font-medium transition-transform active:scale-95 ${
                      followUpTarget?.id === qa.id
                        ? "border-[var(--pb-accent)]/35 bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]"
                        : "border-[var(--pb-border)] bg-[var(--pb-subtle)] text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                    }`}
                  >
                    <CornerDownRight className="h-2.5 w-2.5" />
                    <span>{t("ask.followUp")}</span>
                  </button>

                  {onSaveAsResearch && qa.status === "done" && (
                    <button
                      type="button"
                      disabled={isSavingNote || isSavedNote}
                      onClick={() => {
                        setSavingNoteId(qa.id);
                        void onSaveAsResearch(qa)
                          .then(() => {
                            setSavedNoteIds((prev) => {
                              const next = new Set(prev);
                              next.add(qa.id);
                              return next;
                            });
                          })
                          .catch((err: unknown) => {
                            setSubmitError(
                              err instanceof Error ? err.message : String(err),
                            );
                          })
                          .finally(() => setSavingNoteId(null));
                      }}
                      className={`inline-flex items-center gap-1 rounded-md border px-1.5 py-0.5 text-[10.5px] font-medium transition-transform active:scale-95 disabled:cursor-default ${
                        isSavedNote
                          ? "border-emerald-500/35 bg-emerald-500/15 text-emerald-700 dark:text-emerald-300"
                          : "border-[var(--pb-border)] bg-[var(--pb-subtle)] text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                      }`}
                    >
                      {isSavingNote ? (
                        <Loader2 className="h-2.5 w-2.5 animate-spin" />
                      ) : isSavedNote ? (
                        <Check className="h-2.5 w-2.5" />
                      ) : (
                        <BookMarked className="h-2.5 w-2.5" />
                      )}
                      <span>
                        {isSavedNote ? t("ask.savedNote") : t("ask.saveNote")}
                      </span>
                    </button>
                  )}

                  <button
                    type="button"
                    disabled={isBusy}
                    onClick={() => {
                      setBusyEntryId(qa.id);
                      void Promise.resolve(onDeleteQa(qa.id)).finally(() =>
                        setBusyEntryId(null),
                      );
                    }}
                    aria-label={t("common.delete")}
                    title={t("common.delete")}
                    className="ml-auto inline-flex items-center justify-center rounded-md p-1 text-[var(--pb-text-faint)] transition-colors hover:bg-[var(--pb-danger-soft)] hover:text-[var(--pb-danger)] active:scale-95"
                  >
                    <Trash2 className="h-3 w-3" />
                  </button>
                </div>
              </article>
            );
          })
        )}
      </div>
    </div>
  );
}

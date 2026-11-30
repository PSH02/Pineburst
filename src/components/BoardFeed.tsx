import { WorktreeActions } from "./WorktreeLandModal";
import { DecisionCard } from "./DecisionCard";
import { hubActions } from "../store/useHubStore";
import {
  Fragment,
  useEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent,
  type KeyboardEvent,
} from "react";
import {
  AlertTriangle,
  ArrowRight,
  BellOff,
  BookOpen,
  Check,
  Copy,
  ExternalLink,
  FileCode2,
  FileDiff,
  FlaskConical,
  FolderKanban,
  GitBranch,
  Loader2,
  Paperclip,
  Play,
  RotateCcw,
  Send,
  ShieldCheck,
  Sparkles,
  Terminal,
  X,
} from "lucide-react";
import { useTranslation } from "../i18n";
import type {
  AgentSession,
  AvailableWorkerInfo,
  BoardMessage,
  BoardPostRequest,
  DecisionSummary,
  DiffStat,
  DispatchWorkerRequest,
  ProactiveStatus,
  ProactiveTriggerId,
  RerunVerifyRequest,
  WorkerStatus,
  WorkerTier,
  WorkerView,
} from "../types/pineburst";
import {
  copyToClipboardForAgent,
  formatBoardMessageForAgent,
} from "../utils/agentCopy";
import {
  FruitAvatar,
  PineappleMascot,
  getFruitPastelColor,
  resolveAgentFruit,
  statusToFruitExpression,
  type FruitExpression,
} from "./FruitIcons";

interface BoardFeedProps {
  messages: BoardMessage[];
  agents: AgentSession[];
  workers?: WorkerView[];
  proactiveStatus?: ProactiveStatus | null;
  proactiveEnabled?: boolean;
  activeFilePath: string | null;
  focusedJobId?: string | null;
  onOpenStream?: (runId: string) => void;
  onFocusJob?: (jobId: string) => void;
  onPostBoard: (req: BoardPostRequest) => Promise<unknown> | void;
  onOpenRelatedPath: (path: string, agentId?: string) => void;
  onResetWorker?: (id: string) => Promise<unknown> | void;
  onRetryWithWorker?: (
    workerId: string,
    task: string,
    relatedPath?: string | null,
  ) => Promise<unknown> | void;
  onRerunVerify?: (
    workerId: string,
    req?: RerunVerifyRequest,
  ) => Promise<unknown> | void;
  onViewDiff?: (
    path: string,
    workerId?: string,
    worktreePath?: string | null,
  ) => void;
  onApproveTidyPlan?: (
    planId: string,
    approved: boolean,
  ) => Promise<unknown> | void;
  onMuteProactiveTrigger?: (
    triggerId: ProactiveTriggerId,
    muted: boolean,
  ) => Promise<unknown> | void;
  onDispatchWorker?: (req: DispatchWorkerRequest) => Promise<unknown> | void;
}

interface MentionEntity {
  id: string;
  name: string;
  color: string;
  avatar?: string | null;
  status?: string | null;
}

type WorkerAlertKind =
  | "worker_disabled"
  | "worker_exhausted"
  | "worker_delegated";

interface WorkerAlertMetadata {
  kind: WorkerAlertKind;
  workerId: string | null;
  delegatedTo: string | null;
  task: string | null;
  relatedPath: string | null;
  availableWorkers: AvailableWorkerInfo[];
}

interface WorkerEvidenceMetadata {
  workerId: string | null;
  jobId: string | null;
  tier: WorkerTier | null;
  verified: boolean;
  verifyRan: boolean;
  verifyCmd: string | null;
  verifyExitCode: number | null;
  verifyAttempts: number;
  verifyOutput: string | null;
  status: string | null;
  streamRunId: string | null;
  verifyStreamId: string | null;
  worktreePath: string | null;
  branchName: string | null;
  diffStat: DiffStat | null;
  changedFiles: string[];
  battleTested: boolean;
  decisionSummary: DecisionSummary | null;
}

interface BriefingIssuedMetadata {
  task: string | null;
  pointersCount: number;
  researchCount: number;
  canonicalCount: number;
  excludedCount: number;
  docSectionsCount: number;
  legacyWarningsCount: number;
}

interface ResearchUpdatedMetadata {
  topic: string | null;
  path: string | null;
  status: string | null;
  supersededBy: string | null;
  isStale: boolean;
  staleReason: string | null;
}

interface TidyMoveItem {
  from: string;
  to: string;
  reason: string | null;
}

interface TidyPlanMetadata {
  planId: string;
  status: string | null;
  estimatedBlastRadius: number | null;
  moveCount: number;
  moves: TidyMoveItem[];
}

interface LeaseConflictMetadata {
  resource: string;
  heldBy: string;
  mode: string | null;
  expiresInSec: number | null;
}

interface ProactivePromptMetadata {
  triggerId: ProactiveTriggerId;
  headline: string | null;
  promptText: string;
  relatedPaths: string[];
}

function isWorkerStatus(value: unknown): value is WorkerStatus {
  return (
    value === "standby" ||
    value === "running" ||
    value === "verifying" ||
    value === "disabled" ||
    value === "exhausted"
  );
}

function isWorkerTier(value: unknown): value is WorkerTier {
  return value === "heavy" || value === "standard" || value === "fast";
}

function isProactiveTriggerId(value: unknown): value is ProactiveTriggerId {
  return (
    value === "thrashing" ||
    value === "post_milestone" ||
    value === "hygiene_alert" ||
    value === "welcome_back"
  );
}

function nonEmptyString(value: unknown): string | null {
  return typeof value === "string" && value.trim().length > 0
    ? value.trim()
    : null;
}

function finiteNumber(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function stringList(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return value.filter(
    (item): item is string =>
      typeof item === "string" && item.trim().length > 0,
  );
}

function countFromField(
  meta: Record<string, unknown>,
  countKey: string,
  arrayKey: string,
): number {
  const num = finiteNumber(meta[countKey]);
  if (num !== null) return num;
  const arr = meta[arrayKey];
  return Array.isArray(arr) ? arr.length : 0;
}

function parseDiffStat(raw: unknown): DiffStat | null {
  if (!raw || typeof raw !== "object") return null;
  const rec = raw as Record<string, unknown>;
  const filesChanged = finiteNumber(rec.files_changed);
  const insertions = finiteNumber(rec.insertions);
  const deletions = finiteNumber(rec.deletions);
  const totalLines = finiteNumber(rec.total_lines);
  if (
    filesChanged === null ||
    insertions === null ||
    deletions === null ||
    totalLines === null
  ) {
    return null;
  }
  return {
    files_changed: filesChanged,
    insertions,
    deletions,
    total_lines: totalLines,
    blast_radius_warning: Boolean(rec.blast_radius_warning),
    max_diff_lines: finiteNumber(rec.max_diff_lines),
  };
}

function parseWorkerEvidenceMetadata(
  metadata: Record<string, unknown> | null | undefined,
): WorkerEvidenceMetadata | null {
  if (!metadata || typeof metadata !== "object") return null;
  if (metadata.kind !== "worker_evidence") return null;

  return {
    workerId: nonEmptyString(metadata.worker_id),
    jobId: nonEmptyString(metadata.job_id),
    tier: isWorkerTier(metadata.tier) ? metadata.tier : null,
    verified: Boolean(metadata.verified),
    verifyRan: Boolean(metadata.verify_ran),
    verifyCmd: nonEmptyString(metadata.verify_cmd),
    verifyExitCode: finiteNumber(metadata.verify_exit_code),
    verifyAttempts: finiteNumber(metadata.verify_attempts) ?? 0,
    verifyOutput: nonEmptyString(metadata.verify_output),
    status: nonEmptyString(metadata.status),
    streamRunId: nonEmptyString(metadata.stream_run_id),
    verifyStreamId: nonEmptyString(metadata.verify_stream_id),
    worktreePath: nonEmptyString(metadata.worktree_path),
    branchName: nonEmptyString(metadata.branch_name),
    diffStat: parseDiffStat(metadata.diff_stat),
    changedFiles: stringList(metadata.changed_files),
    battleTested: Boolean(metadata.battle_tested),
    decisionSummary:
      metadata.decision_summary && typeof metadata.decision_summary === "object"
        ? (metadata.decision_summary as DecisionSummary)
        : null,
  };
}

function parseWorkerAlertMetadata(
  metadata: Record<string, unknown> | null | undefined,
): WorkerAlertMetadata | null {
  if (!metadata || typeof metadata !== "object") return null;
  const rawKind = metadata.kind;
  if (
    rawKind !== "worker_disabled" &&
    rawKind !== "worker_exhausted" &&
    rawKind !== "worker_delegated"
  ) {
    return null;
  }

  const availableWorkers: AvailableWorkerInfo[] = [];
  if (Array.isArray(metadata.available_workers)) {
    for (const item of metadata.available_workers) {
      if (!item || typeof item !== "object") continue;
      const rec = item as Record<string, unknown>;
      if (
        typeof rec.id === "string" &&
        rec.id.trim() &&
        typeof rec.display_name === "string" &&
        rec.display_name.trim()
      ) {
        availableWorkers.push({
          id: rec.id,
          display_name: rec.display_name,
          role: typeof rec.role === "string" ? rec.role : "",
          fruit_icon:
            typeof rec.fruit_icon === "string" ? rec.fruit_icon : null,
          status: isWorkerStatus(rec.status) ? rec.status : "standby",
        });
      }
    }
  }

  return {
    kind: rawKind,
    workerId: nonEmptyString(metadata.worker_id),
    delegatedTo: nonEmptyString(metadata.delegated_to),
    task: nonEmptyString(metadata.task),
    relatedPath: nonEmptyString(metadata.related_path),
    availableWorkers,
  };
}

function parseBriefingIssued(
  metadata: Record<string, unknown> | null | undefined,
): BriefingIssuedMetadata | null {
  if (!metadata || typeof metadata !== "object") return null;
  if (metadata.kind !== "briefing_issued") return null;
  return {
    task: nonEmptyString(metadata.task),
    pointersCount:
      finiteNumber(metadata.pointer_count) ??
      countFromField(metadata, "pointers_count", "pointers"),
    researchCount: countFromField(metadata, "research_count", "research"),
    canonicalCount: countFromField(
      metadata,
      "canonical_count",
      "canonical_refs",
    ),
    excludedCount: countFromField(
      metadata,
      "excluded_count",
      "excluded_candidates",
    ),
    docSectionsCount: countFromField(
      metadata,
      "doc_sections_count",
      "doc_sections",
    ),
    legacyWarningsCount: countFromField(
      metadata,
      "legacy_warnings_count",
      "legacy_warnings",
    ),
  };
}

function parseResearchUpdated(
  metadata: Record<string, unknown> | null | undefined,
  fallbackPath: string | null,
): ResearchUpdatedMetadata | null {
  if (!metadata || typeof metadata !== "object") return null;
  if (metadata.kind !== "research_updated") return null;
  const supersededList = stringList(metadata.superseded);
  return {
    topic: nonEmptyString(metadata.topic),
    path: nonEmptyString(metadata.path) ?? fallbackPath,
    status: nonEmptyString(metadata.status),
    supersededBy:
      nonEmptyString(metadata.superseded_by) ??
      (supersededList.length > 0 ? supersededList.join(", ") : null),
    isStale: Boolean(metadata.is_stale),
    staleReason: nonEmptyString(metadata.stale_reason),
  };
}

function parseTidyPlan(
  metadata: Record<string, unknown> | null | undefined,
): TidyPlanMetadata | null {
  if (!metadata || typeof metadata !== "object") return null;
  if (metadata.kind !== "tidy_plan") return null;
  const planId = nonEmptyString(metadata.plan_id);
  if (!planId) return null;

  const moves: TidyMoveItem[] = [];
  if (Array.isArray(metadata.moves)) {
    for (const item of metadata.moves) {
      if (!item || typeof item !== "object") continue;
      const rec = item as Record<string, unknown>;
      const from = nonEmptyString(rec.from);
      const to = nonEmptyString(rec.to);
      if (from && to) {
        moves.push({ from, to, reason: nonEmptyString(rec.reason) });
      }
    }
  }

  return {
    planId,
    status: nonEmptyString(metadata.status),
    estimatedBlastRadius: finiteNumber(metadata.estimated_blast_radius),
    moveCount: finiteNumber(metadata.move_count) ?? moves.length,
    moves,
  };
}

function parseLeaseConflict(
  metadata: Record<string, unknown> | null | undefined,
): LeaseConflictMetadata | null {
  if (!metadata || typeof metadata !== "object") return null;
  if (metadata.kind !== "lease_conflict") return null;
  const resource = nonEmptyString(metadata.resource);
  if (!resource) return null;
  return {
    resource,
    heldBy:
      nonEmptyString(metadata.held_by_name) ??
      nonEmptyString(metadata.held_by) ??
      nonEmptyString(metadata.holder) ??
      "unknown",
    mode: nonEmptyString(metadata.mode),
    expiresInSec: finiteNumber(metadata.expires_in_sec),
  };
}

function parseProactivePrompt(
  metadata: Record<string, unknown> | null | undefined,
  fallbackContent: string,
  fallbackPath: string | null,
): ProactivePromptMetadata | null {
  if (!metadata || typeof metadata !== "object") return null;
  if (metadata.kind !== "proactive_prompt") return null;
  const triggerId = isProactiveTriggerId(metadata.trigger_id)
    ? metadata.trigger_id
    : "post_milestone";
  const promptText =
    nonEmptyString(metadata.prompt_text) ?? fallbackContent.trim();
  const relatedPaths = stringList(metadata.related_paths);
  if (relatedPaths.length === 0 && fallbackPath) {
    relatedPaths.push(fallbackPath);
  }
  return {
    triggerId,
    headline: nonEmptyString(metadata.headline),
    promptText,
    relatedPaths,
  };
}

function tierBadgeMeta(
  tier: WorkerTier,
  t: ReturnType<typeof useTranslation>["t"],
): { label: string; className: string } {
  switch (tier) {
    case "heavy":
      return {
        label: t("hub.tierHeavy"),
        className:
          "border-violet-500/25 bg-violet-500/10 text-violet-700 dark:text-violet-300",
      };
    case "fast":
      return {
        label: t("hub.tierFast"),
        className:
          "border-[var(--pb-accent)]/25 bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]",
      };
    case "standard":
    default:
      return {
        label: t("hub.tierStandard"),
        className:
          "border-[var(--pb-border)] bg-[var(--pb-subtle)] text-[var(--pb-text-muted)]",
      };
  }
}

function formatRelativeTime(
  isoTimestamp: string,
  nowMs: number,
  t: ReturnType<typeof useTranslation>["t"],
): string {
  const parsed = Date.parse(isoTimestamp);
  if (Number.isNaN(parsed)) return "";
  const diffSec = Math.max(0, Math.floor((nowMs - parsed) / 1000));
  if (diffSec < 10) return t("board.justNow");
  if (diffSec < 60) return t("board.secondsAgo", { count: diffSec });
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return t("board.minutesAgo", { count: diffMin });
  const diffHr = Math.floor(diffMin / 60);
  if (diffHr < 24) return t("board.hoursAgo", { count: diffHr });
  return t("board.daysAgo", { count: Math.floor(diffHr / 24) });
}

interface MentionSpan {
  atStart: number;
  tokenEnd: number;
  token: string;
}

function findMentionSpans(content: string): MentionSpan[] {
  const spans: MentionSpan[] = [];
  const regex = /(^|[^\w-])@([A-Za-z0-9_.-]+)/g;
  let match: RegExpExecArray | null;
  while ((match = regex.exec(content)) !== null) {
    const prefixLen = match[1].length;
    const rawToken = match[2];
    const token = rawToken.replace(/\.+$/, "");
    if (!token) continue;
    const atStart = match.index + prefixLen;
    spans.push({
      atStart,
      tokenEnd: atStart + 1 + token.length,
      token,
    });
  }
  return spans;
}

function messageHasMention(msg: BoardMessage, targetAgentId?: string): boolean {
  const spans = findMentionSpans(msg.content);
  if (!targetAgentId) {
    if (msg.to_agent && msg.to_agent.trim().length > 0) return true;
    return spans.length > 0;
  }
  const needle = targetAgentId.toLowerCase();
  if (
    msg.to_agent?.toLowerCase() === needle ||
    msg.to_agent?.toLowerCase() === "all"
  ) {
    return true;
  }
  return spans.some((s) => {
    const lower = s.token.toLowerCase();
    return lower === needle || lower === "all";
  });
}

function renderHighlightedContent(
  content: string,
  agentByIdOrName: Map<string, MentionEntity>,
) {
  const spans = findMentionSpans(content);
  if (spans.length === 0) return content;

  const nodes: React.ReactNode[] = [];
  let cursor = 0;
  spans.forEach((span, idx) => {
    if (span.atStart > cursor) {
      nodes.push(
        <Fragment key={`t-${idx}`}>{content.slice(cursor, span.atStart)}</Fragment>,
      );
    }
    const mentionText = content.slice(span.atStart, span.tokenEnd);
    const tokenLower = span.token.toLowerCase();
    if (tokenLower === "all") {
      nodes.push(
        <span
          key={`m-${idx}`}
          className="mx-0.5 inline-flex items-center rounded bg-[var(--pb-accent-soft)] px-1 py-0.2 font-mono text-[11px] font-medium text-[var(--pb-accent)]"
        >
          {mentionText}
        </span>,
      );
    } else {
      const matched = agentByIdOrName.get(tokenLower);
      const fruit = resolveAgentFruit(matched?.id ?? tokenLower, matched?.avatar);
      const color = matched?.color ?? getFruitPastelColor(fruit);
      nodes.push(
        <span
          key={`m-${idx}`}
          className="mx-0.5 inline-flex items-center rounded px-1 py-0.2 font-mono text-[11px] font-medium text-[var(--pb-text)]"
          style={{
            backgroundColor: `${color}2b`,
          }}
        >
          {mentionText}
        </span>,
      );
    }
    cursor = span.tokenEnd;
  });
  if (cursor < content.length) {
    nodes.push(<Fragment key="tail">{content.slice(cursor)}</Fragment>);
  }
  return nodes;
}

function proactiveTriggerLabel(
  triggerId: ProactiveTriggerId,
  t: ReturnType<typeof useTranslation>["t"],
): string {
  switch (triggerId) {
    case "thrashing":
      return t("proactive.triggerThrashing");
    case "post_milestone":
      return t("proactive.triggerPostMilestone");
    case "hygiene_alert":
      return t("proactive.triggerHygieneAlert");
    case "welcome_back":
      return t("proactive.triggerWelcomeBack");
  }
}

const HIGHLIGHT_KINDS = new Set([
  "worker_evidence",
  "tidy_plan",
  "worker_exhausted",
  "worker_disabled",
  "worktree_landed",
  "worktree_discarded",
  "proactive_prompt",
  "lease_conflict",
  "orchestration_run",
  "orchestration_approved",
  "adversarial_gate",
  "race_completed",
  "worker_dispatch_failed",
  "lever_result",
  "review_resolved",
  "code_note",
  "branch_switched",
  "agent_activity_summary",
]);

function isHighlight(message: BoardMessage): boolean {
  const kind = message.metadata?.kind;
  return typeof kind !== "string" || HIGHLIGHT_KINDS.has(kind);
}

function BoardMessageBody({ content, render }: {
  content: string;
  render: (text: string) => React.ReactNode;
}) {
  const { t } = useTranslation();
  const [expanded, setExpanded] = useState(false);
  const lines = content.split("\n");
  const chars = Array.from(content);
  const collapsible = lines.length > 6 || chars.length > 400;
  const preview = Array.from(lines.slice(0, 6).join("\n")).slice(0, 400).join("");
  return (
    <div className="mt-1 pl-[24px]">
      <p className={`whitespace-pre-wrap break-words text-[12px] leading-relaxed text-[var(--pb-text)] ${collapsible && !expanded ? "line-clamp-6" : ""}`}>
        {render(collapsible && !expanded ? `${preview}…` : content)}
      </p>
      {collapsible && (
        <button type="button" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}
          className="text-[11px] text-[var(--pb-accent)] hover:underline">
          {t(expanded ? "board.showLess" : "board.showMore")}
        </button>
      )}
    </div>
  );
}

function WorkerEvidenceCard({
  msg,
  evidence,
  busyActionKey,
  onRunAction,
  onOpenRelatedPath,
  onViewDiff,
  onRerunVerify,
  onOpenStream,
}: {
  msg: BoardMessage;
  onOpenStream?: (runId: string) => void;
  evidence: WorkerEvidenceMetadata;
  busyActionKey: string | null;
  onRunAction: (
    msgId: number,
    actionKey: string,
    fn: () => Promise<unknown> | void,
  ) => Promise<void>;
  onOpenRelatedPath: (path: string, agentId?: string) => void;
  onViewDiff?: (
    path: string,
    workerId?: string,
    worktreePath?: string | null,
  ) => void;
  onRerunVerify?: (
    workerId: string,
    req?: RerunVerifyRequest,
  ) => Promise<unknown> | void;
}) {
  const { t } = useTranslation();
  const tierMeta = evidence.tier ? tierBadgeMeta(evidence.tier, t) : null;
  const targetPath = evidence.changedFiles[0] ?? msg.related_path ?? null;
  const canViewDiff = Boolean(targetPath);
  const inProgress = evidence.status === "running" || evidence.status === "verifying";
  const canRerunVerify = !inProgress && Boolean(onRerunVerify && evidence.workerId && evidence.verifyCmd);
  const failed = evidence.status === "failed" || (evidence.verifyRan && !evidence.verified);
  const logId = failed
    ? evidence.verifyStreamId ?? evidence.streamRunId
    : evidence.streamRunId ?? evidence.verifyStreamId;
  const verifyPreview = Array.from((evidence.verifyOutput ?? "").split("\n").slice(-5).join("\n")).slice(-400).join("");
  const rerunKey = `verify:${msg.id}:${evidence.workerId ?? ""}`;
  const isRerunning = busyActionKey === rerunKey;

  const openFile = (filePath: string) => {
    if (onViewDiff) {
      onViewDiff(
        filePath,
        evidence.workerId ?? undefined,
        evidence.worktreePath,
      );
    } else {
      onOpenRelatedPath(filePath, evidence.workerId ?? msg.from_agent);
    }
  };

  return (
    <div className="mt-2 ml-[24px] space-y-2 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-elevated)]/75 p-2.5 shadow-[var(--pb-shadow-sm)]">
      {/* Header Badges */}
      <div className="flex flex-wrap items-center gap-1.5">
        {inProgress && (
          <span className="rounded bg-[var(--pb-subtle)] px-1.5 py-0.5 text-[10px]">
            {t(evidence.status === "running" ? "board.jobRunning" : "board.jobVerifying")}
          </span>
        )}
        {!inProgress && (evidence.verifyRan || failed) &&
          (evidence.verified ? (
            <span
              title={
                evidence.verifyExitCode !== null
                  ? `Verify passed (exit ${evidence.verifyExitCode})`
                  : "Verify passed"
              }
              className="inline-flex items-center rounded border border-[var(--pb-accent)]/25 bg-[var(--pb-accent-soft)] px-1.5 py-0.5 text-[10px] font-medium leading-none text-[var(--pb-accent)]"
            >
              {t("board.evidenceVerified")}
            </span>
          ) : (
            <span
              title={
                evidence.verifyExitCode !== null
                  ? `Verify failed (exit ${evidence.verifyExitCode})`
                  : "Verify failed"
              }
              className="inline-flex items-center rounded border border-[var(--pb-danger)]/25 bg-[var(--pb-danger-soft)] px-1.5 py-0.5 text-[10px] font-medium leading-none text-[var(--pb-danger)]"
            >
              {t("board.evidenceFailed")}
            </span>
          ))}

        {evidence.verifyRan && evidence.verifyAttempts > 1 && (
          <span className="inline-flex items-center rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] leading-none tabular-nums text-[var(--pb-text-muted)]">
            {evidence.verifyAttempts} tries
          </span>
        )}

        {tierMeta && (
          <span
            className={`inline-flex items-center rounded border px-1.5 py-0.5 text-[10px] font-medium leading-none ${tierMeta.className}`}
          >
            {tierMeta.label}
          </span>
        )}

        {evidence.branchName && (
          <span
            className="inline-flex max-w-[160px] items-center gap-1 truncate rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] leading-none text-[var(--pb-text-muted)]"
            title={
              evidence.worktreePath
                ? `${evidence.branchName} (${evidence.worktreePath})`
                : evidence.branchName
            }
          >
            <GitBranch className="h-2.5 w-2.5 shrink-0 text-[var(--pb-text-faint)]" />
            <span className="truncate">{evidence.branchName}</span>
          </span>
        )}
      </div>

      {/* Diff Summary + Blast Radius Warning */}
      {evidence.diffStat && (
        <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-[var(--pb-text-muted)]">
          <span className="font-mono text-[10.5px] tabular-nums">
            <span className="text-[var(--pb-accent)]">
              +{evidence.diffStat.insertions}
            </span>{" "}
            /{" "}
            <span className="text-[var(--pb-danger)]">
              -{evidence.diffStat.deletions}
            </span>{" "}
            lines · {evidence.diffStat.files_changed} files
          </span>

          {evidence.diffStat.blast_radius_warning && (
            <span
              className="inline-flex items-center gap-1 rounded border border-[var(--pb-warning)]/30 bg-[var(--pb-warning-soft)] px-1.5 py-0.5 text-[10px] font-medium leading-none text-[var(--pb-warning)]"
              title={
                evidence.diffStat.max_diff_lines != null
                  ? `Diff (${evidence.diffStat.total_lines} lines) exceeds limit of ${evidence.diffStat.max_diff_lines} lines`
                  : `Diff (${evidence.diffStat.total_lines} lines) exceeds blast radius threshold`
              }
            >
              <AlertTriangle className="h-2.5 w-2.5 shrink-0" />
              <span>
                {t("board.blastRadiusWarning")}
                {evidence.diffStat.max_diff_lines != null
                  ? ` (> ${evidence.diffStat.max_diff_lines} lines)`
                  : ""}
              </span>
            </span>
          )}
        </div>
      )}

      {/* Verify Command & Output */}
      {(evidence.verifyCmd || evidence.verifyOutput) && (
        <div className="overflow-hidden rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)]">
          {evidence.verifyCmd && (
            <div className="flex items-center gap-1.5 border-b border-[var(--pb-border)] px-2 py-1 font-mono text-[10.5px] text-[var(--pb-text-muted)]">
              <Terminal className="h-2.5 w-2.5 shrink-0 text-[var(--pb-text-faint)]" />
              <span className="truncate" title={evidence.verifyCmd}>
                {evidence.verifyCmd}
              </span>
            </div>
          )}
          {evidence.verifyOutput && (
            <>
              {failed && (
                <pre className="whitespace-pre-wrap break-words px-2 py-1.5 font-mono text-[10.5px]">
                  {verifyPreview}
                </pre>
              )}
              {(!failed || verifyPreview !== evidence.verifyOutput) && (
                <details className="group/verify px-2 py-1 text-[11px] text-[var(--pb-text-muted)]">
                  <summary className="cursor-pointer text-[var(--pb-accent)]">
                    <span className="group-open/verify:hidden">{t(failed ? "board.showMore" : "board.showVerifyOutput")}</span>
                    <span className="hidden group-open/verify:inline">{t("board.showLess")}</span>
                  </summary>
                  <pre className="max-h-28 overflow-auto whitespace-pre-wrap break-words text-[var(--pb-text)]">
                    {evidence.verifyOutput}
                  </pre>
                </details>
              )}
            </>
          )}
        </div>
      )}

      {/* 10-Second Executive Review DecisionCard */}
      {evidence.decisionSummary && (
        <DecisionCard
          summary={evidence.decisionSummary}
          compact
          onInspectFile={(path, wt) => {
            if (onViewDiff) {
              onViewDiff(path, evidence.workerId ?? undefined, wt ?? evidence.worktreePath);
            } else {
              onOpenRelatedPath(path, evidence.workerId ?? undefined);
            }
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

      {/* Clickable Changed Files */}
      {evidence.changedFiles.length > 0 && (
        <div className="flex flex-wrap items-center gap-1">
          {evidence.changedFiles.map((filePath) => (
            <button
              key={filePath}
              type="button"
              onClick={() => openFile(filePath)}
              title={`Open ${filePath}`}
              className="inline-flex max-w-full items-center gap-1 rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10.5px] text-[var(--pb-text-muted)] transition-colors hover:border-[var(--pb-border-strong)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
            >
              <FileCode2 className="h-2.5 w-2.5 shrink-0 text-[var(--pb-text-faint)]" />
              <span className="truncate">{filePath}</span>
            </button>
          ))}
        </div>
      )}

      {/* Action Row */}
      <div className="flex flex-wrap items-center gap-1.5 border-t border-[var(--pb-border)] pt-1.5">
        {evidence.worktreePath && (
          <WorktreeActions
            key={evidence.worktreePath}
            path={evidence.worktreePath}
            workerId={evidence.workerId}
            jobId={evidence.jobId}
            verified={evidence.verifyRan && evidence.verified}
          />
        )}
        {logId && onOpenStream && (
          <button type="button" onClick={() => onOpenStream(logId)}
            className="inline-flex items-center gap-1 rounded-md border border-[var(--pb-border)] px-2 py-0.5 text-[11px] hover:bg-[var(--pb-hover)]">
            <Terminal className="h-3 w-3" />
            {t("board.viewLog")}
          </button>
        )}
        {canViewDiff && targetPath && (
          <button
            type="button"
            onClick={() => openFile(targetPath)}
            title={targetPath}
            className="inline-flex items-center gap-1 rounded-md border border-[var(--pb-border-strong)] bg-[var(--pb-surface)] px-2 py-0.5 text-[11px] font-medium text-[var(--pb-text)] transition-transform hover:bg-[var(--pb-hover)] active:scale-95"
          >
            <FileDiff className="h-3 w-3 text-[var(--pb-text-muted)]" />
            <span>{t("board.viewDiff")}</span>
          </button>
        )}

        {canRerunVerify && evidence.workerId && (
          <button
            type="button"
            disabled={busyActionKey !== null}
            onClick={() => {
              const wid = evidence.workerId!;
              void onRunAction(msg.id, rerunKey, () =>
                onRerunVerify?.(wid, {
                  verify_cmd: evidence.verifyCmd,
                  worktree_path: evidence.worktreePath,
                  job_id: evidence.jobId,
                }),
              );
            }}
            title={evidence.verifyCmd ?? evidence.workerId}
            className="inline-flex items-center gap-1 rounded-md border border-[var(--pb-border-strong)] bg-[var(--pb-surface)] px-2 py-0.5 text-[11px] font-medium text-[var(--pb-text)] transition-transform hover:bg-[var(--pb-hover)] active:scale-95 disabled:cursor-not-allowed disabled:opacity-50"
          >
            {isRerunning ? (
              <Loader2 className="h-3 w-3 animate-spin" />
            ) : (
              <ShieldCheck className="h-3 w-3 text-[var(--pb-accent)]" />
            )}
            <span>{t("board.rerunVerify")}</span>
          </button>
        )}

        <button
          type="button"
          onClick={() =>
            void copyToClipboardForAgent(
              formatBoardMessageForAgent(msg),
              evidence.workerId ?? msg.from_agent,
            )
          }
          title={t("board.copyMessage")}
          className="ml-auto inline-flex items-center gap-1 rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-text-muted)] transition-transform hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
        >
          <Copy className="h-2.5 w-2.5" />
          <span>{t("copy.forAgent")}</span>
        </button>
      </div>
    </div>
  );
}

export function BoardFeed({
  messages,
  agents,
  workers = [],
  proactiveStatus = null,
  proactiveEnabled = false,
  activeFilePath,
  focusedJobId,
  onOpenStream,
  onFocusJob,
  onPostBoard,
  onOpenRelatedPath,
  onResetWorker,
  onRetryWithWorker,
  onRerunVerify,
  onViewDiff,
  onApproveTidyPlan,
  onMuteProactiveTrigger,
  onDispatchWorker,
}: BoardFeedProps) {
  const { t } = useTranslation();
  const [view, setView] = useState<"highlights" | "mentions" | "all">("highlights");
  const [targetFilter, setTargetFilter] = useState<string>("all");
  const [toAgent, setToAgent] = useState<string>("");
  const [relatedPath, setRelatedPath] = useState<string>("");
  const [draft, setDraft] = useState<string>("");
  const [mentionMatch, setMentionMatch] = useState<{
    start: number;
    end: number;
    query: string;
  } | null>(null);
  const [mentionIndex, setMentionIndex] = useState(0);
  const draftRef = useRef<HTMLTextAreaElement | null>(null);
  const [sending, setSending] = useState(false);
  const [sendError, setSendError] = useState<string | null>(null);
  const [busyActionKey, setBusyActionKey] = useState<string | null>(null);
  const [actionErrors, setActionErrors] = useState<Record<number, string>>({});
  const [resolvedTidyPlans, setResolvedTidyPlans] = useState<
    Record<string, "approved" | "dismissed">
  >({});
  const [dismissedPromptIds, setDismissedPromptIds] = useState<Set<number>>(
    () => new Set(),
  );
  const [nowMs, setNowMs] = useState(() => Date.now());
  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const isNearBottomRef = useRef(true);
  const listEndRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const id = window.setInterval(() => setNowMs(Date.now()), 15_000);
    return () => window.clearInterval(id);
  }, []);

  const agentByIdOrName = useMemo(() => {
    const map = new Map<string, MentionEntity>();
    for (const agent of agents) {
      const entity: MentionEntity = {
        id: agent.id,
        name: agent.name,
        color: agent.color,
        avatar: agent.avatar ?? null,
        status: agent.status,
      };
      map.set(agent.id.toLowerCase(), entity);
      map.set(agent.name.toLowerCase(), entity);
    }
    for (const worker of workers) {
      const entity: MentionEntity = {
        id: worker.id,
        name: worker.display_name,
        color: worker.color,
        avatar: worker.fruit_icon ?? worker.avatar,
        status: worker.status,
      };
      if (!map.has(worker.id.toLowerCase())) {
        map.set(worker.id.toLowerCase(), entity);
      }
      if (!map.has(worker.display_name.toLowerCase())) {
        map.set(worker.display_name.toLowerCase(), entity);
      }
    }
    return map;
  }, [agents, workers]);

  const enabledWorkers = useMemo(
    () =>
      workers.filter(
        (w) =>
          w.enabled &&
          w.status !== "disabled" &&
          w.status !== "exhausted",
      ),
    [workers],
  );

  const mentionCandidates = useMemo(() => {
    const items: Array<{
      id: string;
      label: string;
      subtitle: string;
      avatar: string | null;
    }> = [];
    const seen = new Set<string>();
    for (const w of workers) {
      const key = w.id.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      items.push({
        id: w.id,
        label: w.display_name,
        subtitle: w.role,
        avatar: w.fruit_icon ?? w.avatar,
      });
    }
    for (const a of agents) {
      const key = a.id.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      items.push({
        id: a.id,
        label: a.name,
        subtitle: a.status,
        avatar: a.avatar ?? null,
      });
    }
    if (!seen.has("all")) {
      items.push({
        id: "all",
        label: t("board.allAgents"),
        subtitle: "broadcast",
        avatar: null,
      });
    }
    return items;
  }, [workers, agents, t]);

  const filteredMentions = useMemo(() => {
    if (!mentionMatch) return [];
    const q = mentionMatch.query.toLowerCase();
    if (!q) return mentionCandidates;
    return mentionCandidates.filter(
      (c) =>
        c.id.toLowerCase().includes(q) || c.label.toLowerCase().includes(q),
    );
  }, [mentionCandidates, mentionMatch]);

  const syncMentionMatch = (text: string, cursor: number | null) => {
    const pos = cursor ?? text.length;
    const before = text.slice(0, pos);
    const match = /(^|\s)@([A-Za-z0-9._-]*)$/.exec(before);
    if (!match) {
      setMentionMatch(null);
      return;
    }
    const start = match.index + match[1].length;
    setMentionMatch({ start, end: pos, query: match[2] });
    setMentionIndex(0);
  };

  const applyMentionSelection = (candidateId: string) => {
    if (!mentionMatch) return;
    const insertion = `@${candidateId} `;
    const nextDraft =
      draft.slice(0, mentionMatch.start) +
      insertion +
      draft.slice(mentionMatch.end);
    const nextCursor = mentionMatch.start + insertion.length;
    setDraft(nextDraft);
    setMentionMatch(null);
    setMentionIndex(0);
    requestAnimationFrame(() => {
      const el = draftRef.current;
      if (el) {
        el.focus();
        el.setSelectionRange(nextCursor, nextCursor);
      }
    });
  };

  const runRecoveryAction = async (
    msgId: number,
    actionKey: string,
    fn: () => Promise<unknown> | void,
  ) => {
    if (busyActionKey) return;
    setBusyActionKey(actionKey);
    setActionErrors((prev) => {
      if (!(msgId in prev)) return prev;
      const next = { ...prev };
      delete next[msgId];
      return next;
    });
    try {
      await fn();
    } catch (err: unknown) {
      const msg = err instanceof Error ? err.message : String(err);
      setActionErrors((prev) => ({ ...prev, [msgId]: msg }));
    } finally {
      setBusyActionKey(null);
    }
  };

  const visibleMessages = useMemo(() => messages.filter((msg) => {
    if (dismissedPromptIds.has(msg.id)) return false;
    if (!proactiveEnabled && msg.metadata?.kind === "proactive_prompt") {
      return false;
    }
    if (view === "mentions") {
      return messageHasMention(msg, targetFilter === "all" ? undefined : targetFilter);
    }
    return targetFilter === "all" ||
      msg.from_agent.toLowerCase() === targetFilter.toLowerCase() ||
      messageHasMention(msg, targetFilter);
  }), [messages, view, targetFilter, dismissedPromptIds, proactiveEnabled]);

  const highlights = visibleMessages.filter(isHighlight);
  const hiddenEvents = view === "mentions"
    ? messages.filter(
        (msg) =>
          !dismissedPromptIds.has(msg.id) &&
          (proactiveEnabled || msg.metadata?.kind !== "proactive_prompt") &&
          !isHighlight(msg),
      ).length
    : visibleMessages.length - highlights.length;
  const filteredMessages = view === "highlights" ? highlights : visibleMessages;

  useEffect(() => {
    const el = scrollContainerRef.current;
    if (
      !el ||
      isNearBottomRef.current ||
      el.scrollHeight - el.scrollTop - el.clientHeight < 64
    ) {
      listEndRef.current?.scrollIntoView({ behavior: "smooth", block: "end" });
    }
  }, [filteredMessages.length]);

  const submitPost = async () => {
    const trimmed = draft.trim();
    if (!trimmed || sending) return;
    setSending(true);
    setSendError(null);
    try {
      await onPostBoard({
        from_agent: "user",
        to_agent: toAgent ? toAgent : null,
        content: trimmed,
        related_path: relatedPath.trim() ? relatedPath.trim() : null,
      });
      setDraft("");
      setMentionMatch(null);
      setRelatedPath("");
    } catch (err: unknown) {
      setSendError(err instanceof Error ? err.message : String(err));
    } finally {
      setSending(false);
    }
  };

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    void submitPost();
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (mentionMatch && filteredMentions.length > 0) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setMentionIndex((prev) => (prev + 1) % filteredMentions.length);
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setMentionIndex(
          (prev) =>
            (prev - 1 + filteredMentions.length) % filteredMentions.length,
        );
        return;
      }
      if ((e.key === "Enter" && !e.shiftKey) || e.key === "Tab") {
        e.preventDefault();
        const chosen =
          filteredMentions[mentionIndex] ?? filteredMentions[0];
        if (chosen) applyMentionSelection(chosen.id);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        setMentionMatch(null);
        return;
      }
    }
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      void submitPost();
    }
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col bg-[var(--pb-surface)]">
      {/* Filter Header */}
      <div className="flex items-center justify-between gap-2 border-b border-[var(--pb-border)] px-2.5 py-2">
        <div
          className="inline-flex shrink-0 items-center rounded-lg bg-[var(--pb-subtle)] p-0.5 text-[11px]"
          role="group"
          aria-label="Board Filter"
        >
          {(["highlights", "mentions", "all"] as const).map((mode) => (
            <button key={mode} type="button" aria-pressed={view === mode} onClick={() => setView(mode)}
              className={`rounded-md px-1.5 py-0.5 font-medium ${view === mode
                ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"}`}>
              {t(mode === "all" ? "board.allEvents" : mode === "mentions" ? "board.mentions" : "board.highlights")}
              {mode === "all" && hiddenEvents > 0 && (
                <span className="ml-1 rounded bg-[var(--pb-hover)] px-1 tabular-nums">+{hiddenEvents}</span>
              )}
            </button>
          ))}

        </div>

        <select
          value={targetFilter}
          onChange={(e) => setTargetFilter(e.target.value)}
          aria-label="Filter board by agent"
          className="h-6 min-w-0 max-w-[128px] truncate rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 text-[11px] text-[var(--pb-text-muted)] focus:border-[var(--pb-border-strong)] focus:outline-none"
        >
          <option value="all">{t("board.allAgents")}</option>
          {agents.length > 0 && (
            <optgroup label={t("hub.activeAgents")}>
              {agents.map((agent) => (
                <option key={agent.id} value={agent.id}>
                  {agent.name}
                </option>
              ))}
            </optgroup>
          )}
          {workers.length > 0 && (
            <optgroup label={t("hub.standbyWorkers")}>
              {workers.map((worker) => (
                <option key={worker.id} value={worker.id}>
                  {worker.display_name}
                </option>
              ))}
            </optgroup>
          )}
        </select>
      </div>

      {/* Message Stream */}
      <div
        ref={scrollContainerRef}
        onScroll={(e) => {
          const el = e.currentTarget;
          isNearBottomRef.current =
            el.scrollHeight - el.scrollTop - el.clientHeight < 64;
        }}
        className="flex-1 overflow-y-auto divide-y divide-[var(--pb-border)] select-text"
      >
        {filteredMessages.length === 0 ? (
          <div className="flex flex-col items-center px-4 py-10 text-center">
            <PineappleMascot expression="standby" size={44} className="mb-2.5" />
            <p className="text-[12px] font-medium text-[var(--pb-text)]">
              {t("board.emptyTitle")}
            </p>
            <p className="mt-1 max-w-[220px] text-[11px] leading-relaxed text-[var(--pb-text-faint)]">
              {t("board.emptyHint")}
            </p>
          </div>
        ) : (
          filteredMessages.map((msg) => {
            const matchedSender = agentByIdOrName.get(
              msg.from_agent.toLowerCase(),
            );
            const fruit = resolveAgentFruit(
              msg.from_agent,
              msg.from_agent_avatar ?? matchedSender?.avatar,
            );
            const senderName =
              msg.from_agent_name ?? matchedSender?.name ?? msg.from_agent;
            const targetSession = msg.to_agent
              ? agentByIdOrName.get(msg.to_agent.toLowerCase())
              : undefined;

            const workerAlert = parseWorkerAlertMetadata(msg.metadata);
            const workerEvidence = parseWorkerEvidenceMetadata(msg.metadata);
            const briefingCard = parseBriefingIssued(msg.metadata);
            const researchCard = parseResearchUpdated(
              msg.metadata,
              msg.related_path,
            );
            const tidyCard = parseTidyPlan(msg.metadata);
            const leaseConflictCard = parseLeaseConflict(msg.metadata);
            const proactiveCard = parseProactivePrompt(
              msg.metadata,
              msg.content,
              msg.related_path,
            );

            let avatarExpression: FruitExpression = statusToFruitExpression(
              matchedSender?.status,
            );
            if (workerEvidence?.verifyRan) {
              avatarExpression = workerEvidence.verified
                ? "verified"
                : "exhausted";
            } else if (workerAlert?.kind === "worker_exhausted") {
              avatarExpression = "exhausted";
            } else if (proactiveCard) {
              avatarExpression = "verifying";
            }

            const showRelatedPathChip =
              Boolean(msg.related_path) &&
              (!workerEvidence ||
                !workerEvidence.changedFiles.includes(msg.related_path!)) &&
              !researchCard;

            const showResetButton =
              workerAlert?.kind === "worker_exhausted" &&
              Boolean(workerAlert.workerId) &&
              Boolean(onResetWorker);
            const showRetryButtons =
              (workerAlert?.kind === "worker_exhausted" ||
                workerAlert?.kind === "worker_disabled") &&
              workerAlert.availableWorkers.length > 0 &&
              Boolean(workerAlert.task) &&
              Boolean(onRetryWithWorker);
            const actionError = actionErrors[msg.id];

            const tidyState = tidyCard
              ? resolvedTidyPlans[tidyCard.planId] ??
                (tidyCard.status &&
                tidyCard.status !== "pending" &&
                tidyCard.status !== "proposed"
                  ? tidyCard.status
                  : undefined)
              : undefined;

            const isMutedTrigger = proactiveCard
              ? proactiveStatus?.muted_triggers.includes(
                  proactiveCard.triggerId,
                ) ?? false
              : false;

            const jobId = workerEvidence?.jobId;
            const focused = Boolean(jobId && focusedJobId === jobId);
            return (
              <article
                key={msg.id}
                onClick={jobId && onFocusJob ? (event) => {
                  if (!(event.target as HTMLElement).closest("button, a, input, summary")) onFocusJob(jobId);
                } : undefined}
                className={`group px-3 py-2.5 transition-colors hover:bg-[var(--pb-hover)]/45 ${jobId ? "cursor-pointer" : ""} ${focused ? "ring-1 ring-inset ring-[var(--pb-accent)]" : ""}`}
              >
                <div className="flex items-center justify-between gap-1.5">
                  <div className="flex min-w-0 items-center gap-1.5">
                    <FruitAvatar
                      fruit={fruit}
                      agentId={msg.from_agent}
                      expression={avatarExpression}
                      size={18}
                      className="shrink-0"
                    />
                    {jobId && onFocusJob ? (
                      <button type="button" aria-pressed={focused} onClick={() => onFocusJob(jobId)}
                        title={t("focus.open")} className="truncate text-[12px] font-semibold text-[var(--pb-text)] hover:underline">
                        {senderName}
                      </button>
                    ) : (
                      <span className="truncate text-[12px] font-semibold text-[var(--pb-text)]">{senderName}</span>
                    )}
                    {msg.to_agent && (
                      <span className="inline-flex shrink-0 items-center gap-0.5 font-mono text-[10.5px] text-[var(--pb-text-muted)]">
                        <ArrowRight className="h-2.5 w-2.5 text-[var(--pb-text-faint)]" />
                        <span>@{targetSession?.name ?? msg.to_agent}</span>
                      </span>
                    )}
                  </div>
                  <div className="flex shrink-0 items-center gap-1">
                    <button
                      type="button"
                      onClick={() =>
                        void copyToClipboardForAgent(
                          formatBoardMessageForAgent(msg),
                          senderName,
                        )
                      }
                      title={t("board.copyMessage")}
                      aria-label={t("board.copyMessage")}
                      className="inline-flex h-5 w-5 items-center justify-center rounded text-[var(--pb-text-faint)] opacity-75 transition-all hover:bg-[var(--pb-subtle)] hover:text-[var(--pb-text)] group-hover:opacity-100 active:scale-95"
                    >
                      <Copy className="h-3 w-3" />
                    </button>
                    <span
                      className="text-[10.5px] tabular-nums text-[var(--pb-text-faint)]"
                      title={msg.timestamp}
                    >
                      {formatRelativeTime(msg.timestamp, nowMs, t)}
                    </span>
                  </div>
                </div>

                {workerAlert?.kind === "worker_delegated" &&
                  workerAlert.delegatedTo && (
                    <div className="mt-1 pl-[24px]">
                      <span className="inline-flex items-center gap-1 rounded-md border border-[var(--pb-border)] bg-[var(--pb-accent-soft)] px-1.5 py-0.5 text-[10.5px] font-medium text-[var(--pb-accent)]">
                        <GitBranch className="h-2.5 w-2.5 shrink-0" />
                        <span>delegated_to</span>
                        <span className="font-mono">
                          @{workerAlert.delegatedTo}
                        </span>
                      </span>
                    </div>
                  )}

                {(msg.metadata?.kind === "worktree_landed" || msg.metadata?.kind === "worktree_discarded") && (
                  <div className="mt-1.5 flex flex-wrap gap-1.5 pl-[24px] text-[10.5px] font-medium">
                    <span className="rounded-md bg-[var(--pb-accent-soft)] px-1.5 py-0.5 text-[var(--pb-accent)]">
                      {t(msg.metadata.kind === "worktree_landed" ? "worktree.landed" : "worktree.discarded")}
                    </span>
                    {msg.metadata.post_verify_passed === false && (
                      <span className="rounded-md bg-[var(--pb-warning-soft)] px-1.5 py-0.5 text-[var(--pb-warning)]">
                        {t("worktree.verifyFailed")}
                      </span>
                    )}
                  </div>
                )}

                {msg.content.trim().length > 0 && !proactiveCard && (
                  <BoardMessageBody content={msg.content} render={(text) => renderHighlightedContent(text, agentByIdOrName)} />
                )}

                {msg.metadata?.kind === "lever_result" && (() => {
                  const meta = msg.metadata as Record<string, unknown>;
                  const passed = meta.passed === true;
                  const label =
                    typeof meta.label === "string" && meta.label.trim().length > 0
                      ? meta.label
                      : typeof meta.widget_id === "string"
                        ? meta.widget_id
                        : "lever";
                  const durationMs =
                    typeof meta.duration_ms === "number" ? meta.duration_ms : null;
                  const runId =
                    typeof meta.run_id === "string" ? meta.run_id : null;
                  return (
                    <div className="mt-1.5 ml-[24px] flex flex-wrap items-center gap-1.5 text-[10.5px]">
                      <span
                        className={`inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 font-medium ${
                          passed
                            ? "bg-[var(--pb-success-soft)] text-[var(--pb-success)]"
                            : "bg-[var(--pb-danger-soft)] text-[var(--pb-danger)]"
                        }`}
                      >
                        {passed ? (
                          <Check className="h-3 w-3" />
                        ) : (
                          <AlertTriangle className="h-3 w-3" />
                        )}
                        <span>{t(passed ? "board.leverPassed" : "board.leverFailed")}</span>
                      </span>
                      <span className="font-mono text-[var(--pb-text)]">{label}</span>
                      {durationMs !== null && (
                        <span className="font-mono tabular-nums text-[var(--pb-text-faint)]">
                          {durationMs}ms
                        </span>
                      )}
                      {runId && onOpenStream && (
                        <button
                          type="button"
                          onClick={() => onOpenStream(runId)}
                          className="ml-auto inline-flex items-center gap-1 rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 text-[10.5px] font-medium text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                        >
                          <Terminal className="h-2.5 w-2.5" />
                          <span>{t("board.viewLog")}</span>
                        </button>
                      )}
                    </div>
                  );
                })()}

                {msg.metadata?.kind === "review_resolved" && (() => {
                  const meta = msg.metadata as Record<string, unknown>;
                  const count = typeof meta.count === "number" ? meta.count : 1;
                  const paths = Array.isArray(meta.paths)
                    ? meta.paths.filter((p): p is string => typeof p === "string")
                    : [];
                  return (
                    <div className="mt-1.5 ml-[24px] flex flex-wrap items-center gap-1.5 text-[10.5px]">
                      <span className="inline-flex items-center gap-1 rounded-md bg-[var(--pb-success-soft)] px-1.5 py-0.5 font-medium text-[var(--pb-success)]">
                        <Check className="h-3 w-3" />
                        <span>{t("board.reviewResolved", { count })}</span>
                      </span>
                      {paths.map((rp) => (
                        <button
                          key={rp}
                          type="button"
                          onClick={() => onOpenRelatedPath(rp, msg.from_agent)}
                          className="inline-flex max-w-full items-center gap-1 rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                        >
                          <FileCode2 className="h-2.5 w-2.5 shrink-0" />
                          <span className="truncate">{rp}</span>
                        </button>
                      ))}
                    </div>
                  );
                })()}

                {msg.metadata?.kind === "worker_dispatch_failed" && (() => {
                  const meta = msg.metadata as Record<string, unknown>;
                  const workerId =
                    typeof meta.worker_id === "string" ? meta.worker_id : null;
                  const reason =
                    typeof meta.reason === "string" ? meta.reason : null;
                  return (
                    <div className="mt-1.5 ml-[24px] space-y-1 rounded-lg border border-[var(--pb-warning)]/35 bg-[var(--pb-warning-soft)]/50 px-2.5 py-1.5 text-[10.5px]">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="inline-flex items-center gap-1 font-semibold text-[var(--pb-warning)]">
                          <AlertTriangle className="h-3 w-3" />
                          <span>{t("board.dispatchFailed")}</span>
                        </span>
                        {workerId && (
                          <span className="font-mono text-[var(--pb-text)]">
                            @{workerId}
                          </span>
                        )}
                      </div>
                      {reason && (
                        <p className="font-mono text-[10px] text-[var(--pb-text-muted)] break-words">
                          {reason}
                        </p>
                      )}
                    </div>
                  );
                })()}

                {(msg.metadata?.kind === "adversarial_gate" ||
                  msg.metadata?.kind === "race_completed" ||
                  msg.metadata?.kind === "orchestration_run" ||
                  msg.metadata?.kind === "orchestration_approved") && (() => {
                  const meta = msg.metadata as Record<string, unknown>;
                  const kind = meta.kind as string;
                  if (kind === "adversarial_gate") {
                    const res =
                      meta.result && typeof meta.result === "object"
                        ? (meta.result as Record<string, unknown>)
                        : null;
                    const passed = res?.passed === true;
                    const findingsCount = Array.isArray(res?.findings)
                      ? res.findings.length
                      : null;
                    return (
                      <div className="mt-1.5 ml-[24px] flex flex-wrap items-center gap-1.5 text-[10.5px]">
                        <span
                          className={`inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 font-medium ${
                            passed
                              ? "bg-[var(--pb-success-soft)] text-[var(--pb-success)]"
                              : "bg-[var(--pb-danger-soft)] text-[var(--pb-danger)]"
                          }`}
                        >
                          <ShieldCheck className="h-3 w-3" />
                          <span>{t("board.adversarialGate")}</span>
                        </span>
                        {findingsCount !== null && (
                          <span className="font-mono tabular-nums text-[var(--pb-text-muted)]">
                            findings: {findingsCount}
                          </span>
                        )}
                      </div>
                    );
                  }
                  if (kind === "race_completed") {
                    const session =
                      meta.session && typeof meta.session === "object"
                        ? (meta.session as Record<string, unknown>)
                        : null;
                    const winner =
                      typeof session?.winner_worker_id === "string"
                        ? session.winner_worker_id
                        : null;
                    const candidates = Array.isArray(session?.results)
                      ? session.results.length
                      : null;
                    return (
                      <div className="mt-1.5 ml-[24px] flex flex-wrap items-center gap-1.5 text-[10.5px]">
                        <span className="inline-flex items-center gap-1 rounded-md bg-[var(--pb-accent-soft)] px-1.5 py-0.5 font-medium text-[var(--pb-accent)]">
                          <FlaskConical className="h-3 w-3" />
                          <span>{t("board.raceCompleted")}</span>
                        </span>
                        {winner && (
                          <span className="font-mono text-[var(--pb-text)]">
                            @{winner}
                          </span>
                        )}
                        {candidates !== null && (
                          <span className="font-mono tabular-nums text-[var(--pb-text-faint)]">
                            {candidates} candidates
                          </span>
                        )}
                      </div>
                    );
                  }
                  const phase =
                    typeof meta.phase === "string" ? meta.phase : null;
                  const runId =
                    typeof meta.run_id === "string" ? meta.run_id : null;
                  const summary =
                    meta.decision_summary &&
                    typeof meta.decision_summary === "object"
                      ? (meta.decision_summary as Record<string, unknown>)
                      : null;
                  const confidence =
                    typeof summary?.confidence === "string"
                      ? summary.confidence
                      : null;
                  return (
                    <div className="mt-1.5 ml-[24px] flex flex-wrap items-center gap-1.5 text-[10.5px]">
                      <span className="inline-flex items-center gap-1 rounded-md bg-[var(--pb-accent-soft)] px-1.5 py-0.5 font-medium text-[var(--pb-accent)]">
                        <GitBranch className="h-3 w-3" />
                        <span>
                          {t(
                            kind === "orchestration_approved"
                              ? "board.orchestrationApproved"
                              : "board.orchestrationRun",
                          )}
                        </span>
                      </span>
                      {phase && (
                        <span className="rounded bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)]">
                          {phase}
                        </span>
                      )}
                      {confidence && (
                        <span className="font-mono text-[10px] text-[var(--pb-text-faint)]">
                          {confidence}
                        </span>
                      )}
                      {runId && (
                        <span className="font-mono text-[10px] text-[var(--pb-text-faint)]">
                          {runId.slice(0, 8)}
                        </span>
                      )}
                    </div>
                  );
                })()}

                {showRelatedPathChip && msg.related_path && (
                  <div className="mt-1.5 pl-[24px]">
                    <button
                      type="button"
                      onClick={() =>
                        onOpenRelatedPath(msg.related_path!, msg.from_agent)
                      }
                      title={`Open ${msg.related_path}`}
                      className="inline-flex max-w-full items-center gap-1.5 rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-2 py-0.5 font-mono text-[10.5px] text-[var(--pb-text-muted)] transition-colors hover:border-[var(--pb-border-strong)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                    >
                      <FileCode2 className="h-3 w-3 shrink-0 text-[var(--pb-text-faint)]" />
                      <span className="truncate">{msg.related_path}</span>
                    </button>
                  </div>
                )}

                {workerEvidence && (
                  <WorkerEvidenceCard
                    msg={msg}
                    evidence={workerEvidence}
                    busyActionKey={busyActionKey}
                    onRunAction={runRecoveryAction}
                    onOpenRelatedPath={onOpenRelatedPath}
                    onViewDiff={onViewDiff}
                    onRerunVerify={onRerunVerify}
                    onOpenStream={onOpenStream}
                  />
                )}

                {/* 1) briefing_issued Card */}
                {briefingCard && (
                  <div className="mt-2 ml-[24px] space-y-1.5 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-elevated)]/75 p-2.5 shadow-[var(--pb-shadow-sm)]">
                    <div className="flex items-center justify-between gap-1.5">
                      <span className="inline-flex items-center gap-1 rounded bg-[var(--pb-accent-soft)] px-1.5 py-0.5 text-[10px] font-semibold text-[var(--pb-accent)]">
                        <BookOpen className="h-2.5 w-2.5" />
                        Briefing Issued
                      </span>
                      {briefingCard.docSectionsCount > 0 && (
                        <span className="font-mono text-[10px] tabular-nums text-[var(--pb-text-faint)]">
                          {briefingCard.docSectionsCount} docs
                        </span>
                      )}
                    </div>
                    {briefingCard.task && (
                      <p className="text-[11px] text-[var(--pb-text)]">
                        {briefingCard.task}
                      </p>
                    )}
                    <div className="flex flex-wrap gap-1.5 font-mono text-[10px] tabular-nums text-[var(--pb-text-muted)]">
                      <span className="rounded bg-[var(--pb-subtle)] px-1.5 py-0.5">
                        pointers: {briefingCard.pointersCount}
                      </span>
                      <span className="rounded bg-[var(--pb-subtle)] px-1.5 py-0.5">
                        research: {briefingCard.researchCount}
                      </span>
                      <span className="rounded bg-[var(--pb-subtle)] px-1.5 py-0.5">
                        canonical: {briefingCard.canonicalCount}
                      </span>
                      <span className="rounded bg-[var(--pb-subtle)] px-1.5 py-0.5">
                        excluded: {briefingCard.excludedCount}
                      </span>
                      {briefingCard.legacyWarningsCount > 0 && (
                        <span className="rounded bg-[var(--pb-warning-soft)] px-1.5 py-0.5 text-[var(--pb-warning)]">
                          legacy: {briefingCard.legacyWarningsCount}
                        </span>
                      )}
                    </div>
                  </div>
                )}

                {/* 3) research_updated Card */}
                {researchCard && (
                  <div className="mt-2 ml-[24px] space-y-1.5 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-elevated)]/75 p-2.5 shadow-[var(--pb-shadow-sm)]">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span className="inline-flex items-center gap-1 rounded bg-sky-500/12 px-1.5 py-0.5 text-[10px] font-semibold text-sky-600 dark:text-sky-300">
                        <FlaskConical className="h-2.5 w-2.5" />
                        Research
                      </span>
                      {researchCard.status && (
                        <span className="rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)]">
                          {researchCard.status}
                        </span>
                      )}
                      {researchCard.isStale && (
                        <span className="rounded border border-[var(--pb-warning)]/30 bg-[var(--pb-warning-soft)] px-1.5 py-0.5 font-mono text-[10px] font-semibold text-[var(--pb-warning)]">
                          [STALE]
                        </span>
                      )}
                    </div>
                    {researchCard.topic && (
                      <div className="text-[11.5px] font-medium text-[var(--pb-text)]">
                        {researchCard.topic}
                      </div>
                    )}
                    {researchCard.supersededBy && (
                      <div className="font-mono text-[10px] text-[var(--pb-text-muted)]">
                        superseded_by: {researchCard.supersededBy}
                      </div>
                    )}
                    {researchCard.staleReason && (
                      <div className="text-[10.5px] text-[var(--pb-warning)]">
                        {researchCard.staleReason}
                      </div>
                    )}
                    {researchCard.path && (
                      <button
                        type="button"
                        onClick={() =>
                          onOpenRelatedPath(researchCard.path!, msg.from_agent)
                        }
                        className="inline-flex max-w-full items-center gap-1 rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10.5px] text-[var(--pb-text-muted)] transition-colors hover:border-[var(--pb-border-strong)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                      >
                        <FileCode2 className="h-2.5 w-2.5 shrink-0" />
                        <span className="truncate">{researchCard.path}</span>
                      </button>
                    )}
                  </div>
                )}

                {/* 4) tidy_plan Card */}
                {tidyCard && (
                  <div className="mt-2 ml-[24px] space-y-2 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-elevated)]/75 p-2.5 shadow-[var(--pb-shadow-sm)]">
                    <div className="flex items-center justify-between gap-1.5">
                      <span className="inline-flex items-center gap-1 text-[10.5px] font-semibold text-[var(--pb-text)]">
                        <FolderKanban className="h-3 w-3 text-[var(--pb-accent)]" />
                        Tidy Plan
                      </span>
                      {tidyCard.estimatedBlastRadius !== null && (
                        <span className="font-mono text-[10px] tabular-nums text-[var(--pb-text-faint)]">
                          {tidyCard.moveCount} moves · blast:{" "}
                          {tidyCard.estimatedBlastRadius}
                        </span>
                      )}
                    </div>

                    {tidyCard.moves.length > 0 && (
                      <ul className="space-y-1 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-2">
                        {tidyCard.moves.map((mv, idx) => (
                          <li key={idx} className="space-y-0.5 text-[10.5px]">
                            <div className="flex flex-wrap items-center gap-1 font-mono text-[var(--pb-text)]">
                              <span className="truncate">{mv.from}</span>
                              <ArrowRight className="h-2.5 w-2.5 shrink-0 text-[var(--pb-text-faint)]" />
                              <span className="truncate text-[var(--pb-accent)]">
                                {mv.to}
                              </span>
                            </div>
                            {mv.reason && (
                              <div className="text-[10px] text-[var(--pb-text-muted)]">
                                {mv.reason}
                              </div>
                            )}
                          </li>
                        ))}
                      </ul>
                    )}

                    {tidyState ? (
                      <span className="inline-flex items-center gap-1 rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 text-[10.5px] font-medium text-[var(--pb-text-muted)]">
                        {tidyState}
                      </span>
                    ) : (
                      onApproveTidyPlan && (
                        <div className="flex flex-wrap items-center gap-1.5">
                          <button
                            type="button"
                            disabled={busyActionKey !== null}
                            onClick={() =>
                              void runRecoveryAction(
                                msg.id,
                                `tidy-ok:${tidyCard.planId}`,
                                async () => {
                                  await onApproveTidyPlan(
                                    tidyCard.planId,
                                    true,
                                  );
                                  setResolvedTidyPlans((prev) => ({
                                    ...prev,
                                    [tidyCard.planId]: "approved",
                                  }));
                                },
                              )
                            }
                            className="inline-flex items-center gap-1 rounded-lg bg-[var(--pb-primary-bg)] px-2 py-1 text-[11px] font-medium text-[var(--pb-primary-text)] transition-transform hover:bg-[var(--pb-primary-hover)] active:scale-95 disabled:opacity-50"
                          >
                            <Check className="h-3 w-3" />
                            <span>{t("board.approveInWorktree")}</span>
                          </button>
                          <button
                            type="button"
                            disabled={busyActionKey !== null}
                            onClick={() =>
                              void runRecoveryAction(
                                msg.id,
                                `tidy-no:${tidyCard.planId}`,
                                async () => {
                                  await onApproveTidyPlan(
                                    tidyCard.planId,
                                    false,
                                  );
                                  setResolvedTidyPlans((prev) => ({
                                    ...prev,
                                    [tidyCard.planId]: "dismissed",
                                  }));
                                },
                              )
                            }
                            className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-surface)] px-2 py-1 text-[11px] font-medium text-[var(--pb-text-muted)] transition-transform hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95 disabled:opacity-50"
                          >
                            <X className="h-3 w-3" />
                            <span>{t("board.dismiss")}</span>
                          </button>
                        </div>
                      )
                    )}
                  </div>
                )}

                {/* 6) lease_conflict Card */}
                {leaseConflictCard && (
                  <div className="mt-2 ml-[24px] space-y-1 rounded-xl border border-[var(--pb-danger)]/30 bg-[var(--pb-danger-soft)]/55 p-2.5 shadow-[var(--pb-shadow-sm)]">
                    <div className="flex items-center justify-between gap-1.5">
                      <span className="inline-flex items-center gap-1 text-[10.5px] font-semibold text-[var(--pb-danger)]">
                        <AlertTriangle className="h-3 w-3" />
                        Lease Conflict
                      </span>
                      {leaseConflictCard.mode && (
                        <span className="rounded bg-[var(--pb-elevated)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)]">
                          {leaseConflictCard.mode}
                        </span>
                      )}
                    </div>
                    <div className="font-mono text-[10.5px] text-[var(--pb-text)]">
                      {leaseConflictCard.resource}
                    </div>
                    <div className="text-[10.5px] text-[var(--pb-text-muted)]">
                      Held by{" "}
                      <span className="font-mono font-medium text-[var(--pb-text)]">
                        {leaseConflictCard.heldBy}
                      </span>
                      {leaseConflictCard.expiresInSec !== null && (
                        <span className="ml-1.5 tabular-nums text-[var(--pb-text-faint)]">
                          ({leaseConflictCard.expiresInSec}s)
                        </span>
                      )}
                    </div>
                  </div>
                )}

                {/* 7) proactive_prompt Card */}
                {proactiveCard && (
                  <div className="mt-2 ml-[24px] space-y-2 rounded-xl border border-[var(--pb-accent)]/30 bg-[var(--pb-elevated)]/90 p-2.5 shadow-[var(--pb-shadow-sm)]">
                    <div className="flex flex-wrap items-center justify-between gap-1.5">
                      <span className="inline-flex items-center gap-1 rounded-full bg-[var(--pb-accent-soft)] px-2 py-0.5 text-[10px] font-semibold text-[var(--pb-accent)]">
                        <Sparkles className="h-2.5 w-2.5" />
                        {proactiveTriggerLabel(proactiveCard.triggerId, t)}
                      </span>
                      {isMutedTrigger && (
                        <span className="text-[10px] text-[var(--pb-text-faint)]">
                          Muted
                        </span>
                      )}
                    </div>

                    {proactiveCard.headline && (
                      <div className="text-[11.5px] font-semibold text-[var(--pb-text)]">
                        {proactiveCard.headline}
                      </div>
                    )}

                    <pre className="max-h-36 overflow-y-auto whitespace-pre-wrap break-words rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-2 font-mono text-[10.5px] leading-relaxed text-[var(--pb-text)]">
                      {proactiveCard.promptText}
                    </pre>

                    {proactiveCard.relatedPaths.length > 0 && (
                      <div className="flex flex-wrap gap-1">
                        {proactiveCard.relatedPaths.map((rp) => (
                          <button
                            key={rp}
                            type="button"
                            onClick={() => onOpenRelatedPath(rp, msg.from_agent)}
                            className="inline-flex max-w-full items-center gap-1 rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                          >
                            <FileCode2 className="h-2.5 w-2.5 shrink-0" />
                            <span className="truncate">{rp}</span>
                          </button>
                        ))}
                      </div>
                    )}

                    <div className="flex flex-wrap items-center gap-1.5 border-t border-[var(--pb-border)] pt-1.5">
                      <button
                        type="button"
                        onClick={() =>
                          void copyToClipboardForAgent(
                            proactiveCard.promptText,
                            proactiveCard.headline ??
                              proactiveTriggerLabel(proactiveCard.triggerId, t),
                          )
                        }
                        className="inline-flex items-center gap-1 rounded-lg bg-[var(--pb-primary-bg)] px-2 py-1 text-[10.5px] font-medium text-[var(--pb-primary-text)] transition-transform hover:bg-[var(--pb-primary-hover)] active:scale-95"
                      >
                        <Copy className="h-2.5 w-2.5" />
                        <span>{t("proactive.copyPrompt")}</span>
                      </button>

                      <button
                        type="button"
                        onClick={() => {
                          void copyToClipboardForAgent(
                            proactiveCard.promptText,
                            proactiveCard.headline ??
                              proactiveTriggerLabel(proactiveCard.triggerId, t),
                          );
                          const firstPath = proactiveCard.relatedPaths[0];
                          if (firstPath) {
                            onOpenRelatedPath(firstPath, msg.from_agent);
                          }
                        }}
                        className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-surface)] px-2 py-1 text-[10.5px] font-medium text-[var(--pb-text)] transition-transform hover:bg-[var(--pb-hover)] active:scale-95"
                      >
                        <ExternalLink className="h-2.5 w-2.5" />
                        <span>{t("board.copyAndOpen")}</span>
                      </button>

                      {enabledWorkers.length > 0 &&
                        (onDispatchWorker || onRetryWithWorker) && (
                          <select
                            defaultValue=""
                            aria-label="Dispatch proactive prompt to worker"
                            disabled={busyActionKey !== null}
                            onChange={(e) => {
                              const workerId = e.target.value;
                              if (!workerId) return;
                              e.target.value = "";
                              const related =
                                proactiveCard.relatedPaths[0] ?? null;
                              void runRecoveryAction(
                                msg.id,
                                `proactive-dispatch:${msg.id}:${workerId}`,
                                () =>
                                  onDispatchWorker
                                    ? onDispatchWorker({
                                        worker_id: workerId,
                                        task: proactiveCard.promptText,
                                        related_path: related,
                                        wait_for_result: false,
                                        requested_by: "user",
                                      })
                                    : onRetryWithWorker?.(
                                        workerId,
                                        proactiveCard.promptText,
                                        related,
                                      ),
                              );
                            }}
                            className="h-6 max-w-[125px] truncate rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] px-1.5 text-[10.5px] font-medium text-[var(--pb-text)] focus:outline-none"
                          >
                            <option value="">{t("board.dispatchTo")}</option>
                            {enabledWorkers.map((w) => (
                              <option key={w.id} value={w.id}>
                                {w.display_name}
                              </option>
                            ))}
                          </select>
                        )}

                      <button
                        type="button"
                        onClick={() =>
                          setDismissedPromptIds((prev) => {
                            const next = new Set(prev);
                            next.add(msg.id);
                            return next;
                          })
                        }
                        className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-1 text-[10.5px] text-[var(--pb-text-muted)] transition-transform hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
                      >
                        <X className="h-2.5 w-2.5" />
                        <span>{t("board.dismiss")}</span>
                      </button>

                      {onMuteProactiveTrigger && !isMutedTrigger && (
                        <button
                          type="button"
                          disabled={busyActionKey !== null}
                          onClick={() =>
                            void runRecoveryAction(
                              msg.id,
                              `mute:${proactiveCard.triggerId}`,
                              () =>
                                onMuteProactiveTrigger(
                                  proactiveCard.triggerId,
                                  true,
                                ),
                            )
                          }
                          title={t("proactive.muteTrigger")}
                          className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-1 text-[10.5px] text-[var(--pb-text-muted)] transition-transform hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
                        >
                          <BellOff className="h-2.5 w-2.5" />
                          <span>{t("proactive.muteTrigger")}</span>
                        </button>
                      )}
                    </div>
                  </div>
                )}

                {(showResetButton || showRetryButtons) && workerAlert && (
                  <div className="mt-2 ml-[24px] flex flex-wrap items-center gap-1.5 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-subtle)]/75 px-2 py-1.5">
                    {showResetButton && workerAlert.workerId && (
                      <button
                        type="button"
                        disabled={busyActionKey !== null}
                        onClick={() => {
                          const wid = workerAlert.workerId!;
                          void runRecoveryAction(
                            msg.id,
                            `reset:${msg.id}:${wid}`,
                            () => onResetWorker?.(wid),
                          );
                        }}
                        className="inline-flex items-center gap-1 rounded-md border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2 py-0.5 text-[11px] font-medium text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)] transition-transform hover:bg-[var(--pb-hover)] active:scale-95 disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        {busyActionKey ===
                        `reset:${msg.id}:${workerAlert.workerId}` ? (
                          <Loader2 className="h-3 w-3 animate-spin" />
                        ) : (
                          <RotateCcw className="h-3 w-3 text-[var(--pb-warning)]" />
                        )}
                        <span>
                          {t("hub.resetWorker")} {workerAlert.workerId}
                        </span>
                      </button>
                    )}

                    {showRetryButtons &&
                      workerAlert.task &&
                      workerAlert.availableWorkers.map((w) => {
                        const key = `retry:${msg.id}:${w.id}`;
                        return (
                          <button
                            key={w.id}
                            type="button"
                            disabled={busyActionKey !== null}
                            onClick={() => {
                              const task = workerAlert.task!;
                              const related = workerAlert.relatedPath ?? null;
                              void runRecoveryAction(msg.id, key, () =>
                                onRetryWithWorker?.(w.id, task, related),
                              );
                            }}
                            title={
                              w.role
                                ? `${t("board.retryWith")} ${w.display_name} (${w.role})`
                                : `${t("board.retryWith")} ${w.display_name}`
                            }
                            className="inline-flex items-center gap-1 rounded-md bg-[var(--pb-primary-bg)] px-2 py-0.5 text-[11px] font-medium text-[var(--pb-primary-text)] shadow-[var(--pb-shadow-sm)] transition-transform hover:bg-[var(--pb-primary-hover)] active:scale-95 disabled:cursor-not-allowed disabled:opacity-50"
                          >
                            {busyActionKey === key ? (
                              <Loader2 className="h-3 w-3 animate-spin" />
                            ) : (
                              <Play className="h-3 w-3" />
                            )}
                            <span>
                              {t("board.retryWith")} {w.display_name}
                            </span>
                          </button>
                        );
                      })}
                  </div>
                )}

                {actionError && (
                  <p className="mt-1 pl-[24px] text-[10.5px] text-[var(--pb-danger)]">
                    {actionError}
                  </p>
                )}
              </article>
            );
          })
        )}
        <div ref={listEndRef} />
      </div>

      {/* Inline Composer */}
      <form
        onSubmit={handleSubmit}
        className="space-y-1.5 border-t border-[var(--pb-border)] bg-[var(--pb-surface)] p-2.5"
      >
        <div className="flex items-center gap-1.5">
          <select
            value={toAgent}
            onChange={(e) => setToAgent(e.target.value)}
            aria-label="Target agent"
            className="h-6 max-w-[128px] truncate rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 text-[11px] text-[var(--pb-text-muted)] focus:border-[var(--pb-border-strong)] focus:outline-none"
          >
            <option value="">{t("board.toBroadcast")}</option>
            <option value="all">{t("board.allAgents")}</option>
            {agents.length > 0 && (
              <optgroup label={t("hub.activeAgents")}>
                {agents.map((agent) => (
                  <option key={agent.id} value={agent.id}>
                    @{agent.name}
                  </option>
                ))}
              </optgroup>
            )}
            {workers.length > 0 && (
              <optgroup label={t("hub.standbyWorkers")}>
                {workers.map((worker) => (
                  <option key={worker.id} value={worker.id}>
                    @{worker.id} ({worker.display_name})
                  </option>
                ))}
              </optgroup>
            )}
          </select>

          <div className="flex min-w-0 flex-1 items-center gap-1">
            <input
              type="text"
              value={relatedPath}
              onChange={(e) => setRelatedPath(e.target.value)}
              placeholder={t("board.relatedPathPlaceholder")}
              className="h-6 min-w-0 flex-1 rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-2 font-mono text-[11px] text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-border-strong)] focus:bg-[var(--pb-elevated)] focus:outline-none"
            />
            {activeFilePath && (
              <button
                type="button"
                onClick={() => setRelatedPath(activeFilePath)}
                title={`${t("board.attachFile")}: ${activeFilePath}`}
                className="inline-flex h-6 shrink-0 items-center justify-center rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 text-[var(--pb-text-muted)] transition-transform hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
              >
                <Paperclip className="h-3 w-3" />
              </button>
            )}
          </div>
        </div>

        <div className="relative flex items-end gap-1.5">
          {mentionMatch && filteredMentions.length > 0 && (
            <div
              role="listbox"
              aria-label="Mention agent or worker"
              className="absolute right-0 bottom-full left-0 z-30 mb-1.5 max-h-44 overflow-y-auto rounded-xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] p-1 shadow-[var(--pb-shadow-md)]"
            >
              {filteredMentions.map((item, idx) => {
                const active = idx === mentionIndex;
                return (
                  <button
                    key={item.id}
                    type="button"
                    role="option"
                    aria-selected={active}
                    onMouseDown={(e) => {
                      e.preventDefault();
                      applyMentionSelection(item.id);
                    }}
                    className={`flex w-full items-center justify-between gap-2 rounded-lg px-2 py-1 text-left text-[11px] transition-colors ${
                      active
                        ? "bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]"
                        : "text-[var(--pb-text)] hover:bg-[var(--pb-hover)]"
                    }`}
                  >
                    <span className="flex min-w-0 items-center gap-1.5">
                      {item.avatar ? (
                        <FruitAvatar
                          fruit={item.avatar}
                          agentId={item.id}
                          size={14}
                          className="shrink-0"
                        />
                      ) : (
                        <span className="inline-flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-full bg-[var(--pb-subtle)] font-mono text-[9px] text-[var(--pb-text-muted)]">
                          @
                        </span>
                      )}
                      <span className="truncate font-mono font-medium">
                        @{item.id}
                      </span>
                      <span className="truncate text-[10.5px] text-[var(--pb-text-muted)]">
                        {item.label}
                      </span>
                    </span>
                    <span className="shrink-0 truncate max-w-[110px] text-[10px] text-[var(--pb-text-faint)]">
                      {item.subtitle}
                    </span>
                  </button>
                );
              })}
            </div>
          )}
          <textarea
            ref={draftRef}
            rows={2}
            value={draft}
            onChange={(e) => {
              const next = e.target.value;
              setDraft(next);
              syncMentionMatch(next, e.target.selectionStart);
            }}
            onClick={(e) =>
              syncMentionMatch(draft, e.currentTarget.selectionStart)
            }
            onKeyDown={handleKeyDown}
            placeholder={t("board.placeholder")}
            className="min-h-[44px] flex-1 resize-none rounded-xl border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-2.5 py-1.5 text-[12px] text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-border-strong)] focus:bg-[var(--pb-elevated)] focus:outline-none"
          />
          <button
            type="submit"
            disabled={!draft.trim() || sending}
            title={t("board.send")}
            className="inline-flex h-8 shrink-0 items-center justify-center gap-1 rounded-xl bg-[var(--pb-primary-bg)] px-2.5 text-[11.5px] font-medium text-[var(--pb-primary-text)] transition-transform hover:bg-[var(--pb-primary-hover)] active:scale-95 disabled:cursor-not-allowed disabled:opacity-40"
          >
            <Send className="h-3.5 w-3.5" />
          </button>
        </div>

        {sendError && (
          <p className="text-[10.5px] text-[var(--pb-danger)]">{sendError}</p>
        )}
      </form>
    </div>
  );
}

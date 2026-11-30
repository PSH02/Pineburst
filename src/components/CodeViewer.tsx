import { WorktreeActions } from "./WorktreeLandModal";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { javascript } from "@codemirror/lang-javascript";
import { json } from "@codemirror/lang-json";
import { markdown } from "@codemirror/lang-markdown";
import { python } from "@codemirror/lang-python";
import { rust } from "@codemirror/lang-rust";
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import {
  Compartment,
  EditorState,
  type Extension,
  type RangeSet,
  RangeSetBuilder,
  StateEffect,
  StateField,
} from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  gutter,
  GutterMarker,
  highlightActiveLine,
  highlightActiveLineGutter,
  lineNumbers,
  WidgetType,
} from "@codemirror/view";
import { tags } from "@lezer/highlight";
import {
  ChevronLeft,
  ChevronRight,
  Copy,
  FileCode2,
  GitBranch,
  GitCompare,
  MessageSquareText,
  MessageSquarePlus,
  Radio,
  Search,
  Sparkles,
} from "lucide-react";
import { useTranslation } from "../i18n";
import type {
  AgentSession,
  CatalogEntry,
  CodeLocation,
  CreateReviewRequest,
  ReviewItem,
  FilePayload,
  InlineNote,
  LineDiff,
  PulseCursor,
  QaContext,
  TrajectoryEvent,
} from "../types/pineburst";
import type { ThemeMode } from "../store/useHubStore";
import {
  copyToClipboardForAgent,
  formatCodeForAgent,
  formatDiffForAgent,
  isAgentCopyDefaultEnabled,
} from "../utils/agentCopy";
import {
  FruitAvatar,
  PineappleMascot,
  resolveAgentFruit,
  statusToFruitExpression,
  type FruitExpression,
} from "./FruitIcons";

interface CodeViewerProps {
  file: FilePayload | null;
  location: CodeLocation | null;
  pulses: PulseCursor[];
  replayEvent?: TrajectoryEvent | null;
  agents?: AgentSession[];
  theme?: ThemeMode;
  onQuickAsk?: (ctx: QaContext) => void;
  reviews?: ReviewItem[];
  focusedJobId?: string | null;
  onCreateReview?: (request: CreateReviewRequest) => Promise<ReviewItem>;
  diffs?: Record<string, LineDiff[]>;
  worktreeDiffs?: Record<string, Record<string, LineDiff[]>>;
  catalogEntries?: CatalogEntry[];
  onOpenFile?: (path: string, worktreePath?: string) => void;
  onGraphSymbol?: (path: string, symbolName: string) => void;
}

interface OverlayPayload {
  location: CodeLocation | null;
  replayEvent?: TrajectoryEvent | null;
  activePath: string;
  pulses: PulseCursor[];
  notes: InlineNote[];
  diffs: LineDiff[];
  readingLabel: string;
  editingLabel: string;
  agentStatusById: Record<string, string>;
  reviews: ReviewItem[];
  reviewLabel: string;
}

interface SelectionOverlay {
  text: string;
  startLine: number;
  endLine: number;
  top: number;
  left: number;
  below: number;
}

const widgetRoots = new WeakMap<HTMLElement, Root>();

function unmountWidgetRoot(dom: HTMLElement): void {
  const root = widgetRoots.get(dom);
  if (root) {
    widgetRoots.delete(dom);
    queueMicrotask(() => root.unmount());
  }
}

function isEditableElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.closest(".cm-editor")) return false;
  const tag = target.tagName;
  return (
    tag === "INPUT" ||
    tag === "TEXTAREA" ||
    tag === "SELECT" ||
    target.isContentEditable
  );
}

function basename(filePath: string): string {
  const parts = filePath.split(/[\\/]/);
  return parts[parts.length - 1] || filePath;
}

const pineDarkHighlightStyle = HighlightStyle.define([
  { tag: [tags.keyword, tags.controlKeyword, tags.operatorKeyword], color: "#C678DD" },
  { tag: [tags.moduleKeyword, tags.definitionKeyword], color: "#D58BE8" },
  { tag: [tags.operator, tags.punctuation], color: "#9AA2B1" },
  { tag: [tags.bracket], color: "#717987" },
  { tag: [tags.string, tags.special(tags.string)], color: "#98C379" },
  { tag: [tags.number, tags.integer, tags.float], color: "#D19A66" },
  { tag: [tags.bool, tags.null, tags.atom], color: "#D19A66" },
  { tag: [tags.comment, tags.lineComment, tags.blockComment], color: "#68707E", fontStyle: "italic" },
  { tag: [tags.function(tags.variableName), tags.function(tags.propertyName)], color: "#61AFEF" },
  { tag: [tags.definition(tags.variableName), tags.definition(tags.propertyName)], color: "#7CC0F5" },
  { tag: [tags.typeName, tags.className, tags.namespace], color: "#E5C07B" },
  { tag: [tags.propertyName, tags.attributeName], color: "#E06C75" },
  { tag: [tags.tagName], color: "#E06C75" },
  { tag: [tags.meta, tags.macroName], color: "#56B6C2" },
  { tag: [tags.heading], color: "#61AFEF", fontWeight: "700" },
  { tag: [tags.strong], fontWeight: "700", color: "#F4F4F5" },
  { tag: [tags.emphasis], fontStyle: "italic", color: "#E4E4E7" },
  { tag: [tags.link, tags.url], color: "#56B6C2", textDecoration: "underline" },
  { tag: [tags.monospace], color: "#98C379" },
]);

const pineLightHighlightStyle = HighlightStyle.define([
  { tag: [tags.keyword, tags.controlKeyword, tags.operatorKeyword], color: "#CF222E" },
  { tag: [tags.moduleKeyword, tags.definitionKeyword], color: "#A40E26" },
  { tag: [tags.operator, tags.punctuation], color: "#57606A" },
  { tag: [tags.bracket], color: "#6E7781" },
  { tag: [tags.string, tags.special(tags.string)], color: "#0A3069" },
  { tag: [tags.number, tags.integer, tags.float], color: "#0550AE" },
  { tag: [tags.bool, tags.null, tags.atom], color: "#0550AE" },
  { tag: [tags.comment, tags.lineComment, tags.blockComment], color: "#6E7781", fontStyle: "italic" },
  { tag: [tags.function(tags.variableName), tags.function(tags.propertyName)], color: "#8250DF" },
  { tag: [tags.definition(tags.variableName), tags.definition(tags.propertyName)], color: "#6639BA" },
  { tag: [tags.typeName, tags.className, tags.namespace], color: "#953800" },
  { tag: [tags.propertyName, tags.attributeName], color: "#0550AE" },
  { tag: [tags.tagName], color: "#116329" },
  { tag: [tags.meta, tags.macroName], color: "#953800" },
  { tag: [tags.heading], color: "#0550AE", fontWeight: "700" },
  { tag: [tags.strong], fontWeight: "700", color: "#111113" },
  { tag: [tags.emphasis], fontStyle: "italic", color: "#24292F" },
  { tag: [tags.link, tags.url], color: "#0969DA", textDecoration: "underline" },
  { tag: [tags.monospace], color: "#116329" },
]);

function resolveLanguageExtension(path: string, languageHint?: string): Extension {
  const ext = (path.split(".").pop() || languageHint || "").toLowerCase();
  switch (ext) {
    case "rs":
    case "rust":
      return rust();
    case "ts":
      return javascript({ typescript: true });
    case "tsx":
      return javascript({ typescript: true, jsx: true });
    case "jsx":
      return javascript({ jsx: true });
    case "js":
    case "mjs":
    case "cjs":
    case "javascript":
      return javascript();
    case "py":
    case "python":
      return python();
    case "json":
    case "jsonc":
      return json();
    case "md":
    case "markdown":
    case "mdx":
      return markdown();
    default:
      return [];
  }
}

function clampLine(line: number, maxLines: number): number {
  if (maxLines <= 0) return 1;
  return Math.max(1, Math.min(line, maxLines));
}

class InlineNoteWidget extends WidgetType {
  constructor(
    readonly note: InlineNote,
    readonly expression: FruitExpression,
  ) {
    super();
  }

  eq(other: InlineNoteWidget): boolean {
    return (
      this.note.id === other.note.id &&
      this.note.note === other.note.note &&
      this.note.title === other.note.title &&
      this.note.start_line === other.note.start_line &&
      this.note.end_line === other.note.end_line &&
      this.note.agent_avatar === other.note.agent_avatar &&
      this.expression === other.expression
    );
  }

  toDOM(): HTMLElement {
    const card = document.createElement("div");
    card.className = "cm-pine-note-card";
    card.style.setProperty("--pine-note-color", this.note.agent_color || "#10b981");

    const header = document.createElement("div");
    header.className = "cm-pine-note-header";

    const agentWrap = document.createElement("span");
    agentWrap.className = "cm-pine-note-agent";

    const fruit = resolveAgentFruit(
      this.note.agent_id,
      this.note.agent_avatar,
    );
    const avatarSpan = document.createElement("span");
    avatarSpan.className = "inline-flex shrink-0 items-center justify-center";
    const root = createRoot(avatarSpan);
    root.render(
      <FruitAvatar
        fruit={fruit}
        agentId={this.note.agent_id}
        size={14}
        expression={this.expression}
      />,
    );
    widgetRoots.set(card, root);

    const name = document.createElement("span");
    name.textContent = this.note.agent_name;

    agentWrap.appendChild(avatarSpan);
    agentWrap.appendChild(name);

    const range = document.createElement("span");
    range.className = "cm-pine-note-range";
    range.textContent =
      this.note.end_line > this.note.start_line
        ? `L${this.note.start_line}–${this.note.end_line}`
        : `L${this.note.start_line}`;

    header.appendChild(agentWrap);
    header.appendChild(range);
    card.appendChild(header);

    if (this.note.title) {
      const titleEl = document.createElement("div");
      titleEl.className = "cm-pine-note-title";
      titleEl.textContent = this.note.title;
      card.appendChild(titleEl);
    }

    const body = document.createElement("div");
    body.className = "cm-pine-note-body";
    body.textContent = this.note.note;
    card.appendChild(body);

    return card;
  }

  destroy(dom: HTMLElement): void {
    unmountWidgetRoot(dom);
  }

  ignoreEvent(): boolean {
    return true;
  }
}

class PulsePillWidget extends WidgetType {
  constructor(
    readonly pulse: PulseCursor,
    readonly actionLabel: string,
    readonly expression: FruitExpression,
  ) {
    super();
  }

  eq(other: PulsePillWidget): boolean {
    return (
      this.pulse.agent_id === other.pulse.agent_id &&
      this.pulse.action === other.pulse.action &&
      this.pulse.start_line === other.pulse.start_line &&
      this.pulse.end_line === other.pulse.end_line &&
      this.pulse.agent_color === other.pulse.agent_color &&
      this.pulse.agent_avatar === other.pulse.agent_avatar &&
      this.actionLabel === other.actionLabel &&
      this.expression === other.expression
    );
  }

  toDOM(): HTMLElement {
    const pill = document.createElement("span");
    pill.className = "cm-pine-pulse-pill";
    pill.style.setProperty("--pine-pulse-color", this.pulse.agent_color || "#38bdf8");

    const fruit = resolveAgentFruit(
      this.pulse.agent_id,
      this.pulse.agent_avatar,
    );
    const avatarSpan = document.createElement("span");
    avatarSpan.className = "inline-flex shrink-0 items-center justify-center";
    const root = createRoot(avatarSpan);
    root.render(
      <FruitAvatar
        fruit={fruit}
        agentId={this.pulse.agent_id}
        size={14}
        expression={this.expression}
      />,
    );
    widgetRoots.set(pill, root);

    const lineText =
      this.pulse.end_line > this.pulse.start_line
        ? `L${this.pulse.start_line}-${this.pulse.end_line}`
        : `L${this.pulse.start_line}`;

    const label = document.createElement("span");
    label.textContent = `${this.pulse.agent_name} · ${this.actionLabel} ${lineText}`;

    pill.appendChild(avatarSpan);
    pill.appendChild(label);
    return pill;
  }

  destroy(dom: HTMLElement): void {
    unmountWidgetRoot(dom);
  }

  ignoreEvent(): boolean {
    return true;
  }
}

class DeletedOldTextWidget extends WidgetType {
  constructor(readonly oldText: string, readonly line: number) {
    super();
  }

  eq(other: DeletedOldTextWidget): boolean {
    return this.oldText === other.oldText && this.line === other.line;
  }

  toDOM(): HTMLElement {
    const badge = document.createElement("span");
    badge.title = `Deleted previous content:\n${this.oldText}`;
    badge.className =
      "ml-3 inline-flex items-center rounded border border-[var(--pb-danger)]/35 bg-[var(--pb-danger-soft)] px-1.5 py-0.2 font-mono text-[10px] text-[var(--pb-danger)]";
    const preview =
      this.oldText.length > 48
        ? `${this.oldText.slice(0, 48).replace(/\s+/g, " ")}…`
        : this.oldText.replace(/\s+/g, " ");
    badge.textContent = `- ${preview}`;
    badge.dataset.reviewLine = String(this.line);
    badge.classList.add("select-text");
    return badge;
  }

  ignoreEvent(): boolean {
    return true;
  }
}

class ReviewCommentWidget extends WidgetType {
  constructor(readonly review: ReviewItem, readonly label: string) {
    super();
  }

  eq(other: ReviewCommentWidget) {
    return this.review.id === other.review.id && this.label === other.label
      && this.review.comment === other.review.comment;
  }

  toDOM() {
    const row = document.createElement("div");
    row.className = "mx-2 my-1 flex items-baseline gap-2 rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-2 py-1 text-[11px]";
    const badge = document.createElement("span");
    badge.className = "shrink-0 font-medium text-[var(--pb-accent)]";
    badge.textContent = this.label;
    const comment = document.createElement("span");
    comment.className = "min-w-0 whitespace-pre-wrap break-words text-[var(--pb-text)]";
    comment.textContent = this.review.comment;
    row.append(badge, comment);
    return row;
  }
}

function ReviewPopover({ selection, onClose, onSubmit }: {
  selection: SelectionOverlay;
  onClose: () => void;
  onSubmit: (comment: string) => Promise<ReviewItem>;
}) {
  const { t } = useTranslation();
  const [comment, setComment] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  return (
    <form className="absolute z-30 w-72 rounded-xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] p-2 shadow-[var(--pb-shadow-md)]"
      style={{ top: selection.below, left: selection.left }}
      onMouseDown={(event) => event.stopPropagation()}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.stopPropagation();
          onClose();
        }
      }}
      onSubmit={async (event) => {
        event.preventDefault();
        if (!comment.trim() || busy) return;
        setBusy(true);
        setError(null);
        try { await onSubmit(comment.trim()); onClose(); }
        catch (error) { setError(String(error)); }
        finally { setBusy(false); }
      }}>
      <div className="flex items-center gap-1.5">
        <input autoFocus value={comment} onChange={(event) => setComment(event.target.value)}
          aria-label={t("review.comment")} placeholder={t("review.comment")}
          className="min-w-0 flex-1 rounded-md border border-[var(--pb-border)] bg-[var(--pb-surface)] px-2 py-1 text-xs outline-none focus:border-[var(--pb-accent)]" />
        <button type="submit" disabled={busy || !comment.trim()}
          className="rounded-md bg-[var(--pb-accent-soft)] px-2 py-1 text-xs text-[var(--pb-accent)] disabled:opacity-50">
          {t("common.save")}
        </button>
      </div>
      {error && <p role="alert" className="mt-1 break-words text-xs text-[var(--pb-danger)]">{error}</p>}
    </form>
  );
}

class DiffGutterMarker extends GutterMarker {
  constructor(readonly diff: LineDiff) {
    super();
  }

  eq(other: DiffGutterMarker): boolean {
    return (
      this.diff.line === other.diff.line &&
      this.diff.kind === other.diff.kind &&
      this.diff.old_text === other.diff.old_text
    );
  }

  toDOM(): HTMLElement {
    const el = document.createElement("span");
    if (this.diff.kind === "added") {
      el.textContent = "+";
      el.className = "text-[var(--pb-accent)]";
      el.title = "Added line";
    } else if (this.diff.kind === "modified") {
      el.textContent = "~";
      el.className = "text-[var(--pb-warning)]";
      el.title = this.diff.old_text
        ? `Modified (was: ${this.diff.old_text})`
        : "Modified line";
    } else {
      el.textContent = "-";
      el.className = "text-[var(--pb-danger)]";
      el.title = this.diff.old_text
        ? `Deleted below/here:\n${this.diff.old_text}`
        : "Deleted line(s)";
    }
    return el;
  }
}

const setOverlaysEffect = StateEffect.define<OverlayPayload>();

function buildDecorations(state: EditorState, payload: OverlayPayload): DecorationSet {
  const doc = state.doc;
  const maxLines = doc.lines;
  const items: Array<{ from: number; to: number; deco: Decoration }> = [];

  for (const review of payload.reviews) {
    const line = doc.line(clampLine(review.start_line, maxLines));
    items.push({
      from: line.from, to: line.from,
      deco: Decoration.widget({
        widget: new ReviewCommentWidget(review, payload.reviewLabel), block: true, side: -1,
      }),
    });
  }

  // 1. Inline notes
  for (const note of payload.notes) {
    const startLn = clampLine(note.start_line, maxLines);
    const line = doc.line(startLn);
    const agentStatus = payload.agentStatusById[note.agent_id] ?? "idle";
    items.push({
      from: line.from,
      to: line.from,
      deco: Decoration.widget({
        widget: new InlineNoteWidget(note, statusToFruitExpression(agentStatus)),
        block: true,
        side: -1,
      }),
    });
  }

  // 2. Active location or replay range highlight
  const highlightTarget =
    payload.replayEvent && payload.replayEvent.path === payload.activePath
      ? payload.replayEvent
      : payload.location && payload.location.path === payload.activePath
        ? payload.location
        : null;

  if (highlightTarget) {
    const start = clampLine(highlightTarget.start_line, maxLines);
    const end = clampLine(
      Math.max(highlightTarget.end_line, start),
      maxLines,
    );
    for (let ln = start; ln <= end; ln++) {
      const line = doc.line(ln);
      items.push({
        from: line.from,
        to: line.from,
        deco: Decoration.line({ attributes: { class: "cm-pine-active-range" } }),
      });
    }
  }

  // 3. Diff line highlights
  for (const diff of payload.diffs) {
    const ln = clampLine(diff.line, maxLines);
    const line = doc.line(ln);
    const cls =
      diff.kind === "added"
        ? "cm-pine-diff-added"
        : diff.kind === "modified"
          ? "cm-pine-diff-modified"
          : "cm-pine-diff-deleted";
    items.push({
      from: line.from,
      to: line.from,
      deco: Decoration.line({ attributes: { class: cls } }),
    });
    if (diff.kind === "deleted" && diff.old_text) {
      items.push({
        from: line.to,
        to: line.to,
        deco: Decoration.widget({
          widget: new DeletedOldTextWidget(diff.old_text, diff.line),
          side: 2,
        }),
      });
    }
  }

  // 4. Live Pulse cursors
  for (const pulse of payload.pulses) {
    const start = clampLine(pulse.start_line, maxLines);
    const end = clampLine(Math.max(pulse.end_line, start), maxLines);
    for (let ln = start; ln <= end; ln++) {
      const line = doc.line(ln);
      items.push({
        from: line.from,
        to: line.from,
        deco: Decoration.line({
          attributes: {
            class: "cm-pine-pulse-line",
            style: `--pine-pulse-color: ${pulse.agent_color || "#38bdf8"}`,
          },
        }),
      });
    }
    const firstLine = doc.line(start);
    const actionLabel =
      pulse.action === "edit" ? payload.editingLabel : payload.readingLabel;
    const expression = statusToFruitExpression(
      pulse.action === "edit" ? "editing" : "reading",
    );
    items.push({
      from: firstLine.to,
      to: firstLine.to,
      deco: Decoration.widget({
        widget: new PulsePillWidget(pulse, actionLabel, expression),
        side: 1,
      }),
    });
  }

  items.sort((a, b) => a.from - b.from || a.deco.startSide - b.deco.startSide);
  const builder = new RangeSetBuilder<Decoration>();
  for (const item of items) {
    builder.add(item.from, item.to, item.deco);
  }
  return builder.finish();
}

function buildDiffGutter(
  state: EditorState,
  diffs: LineDiff[],
): RangeSet<GutterMarker> {
  const doc = state.doc;
  const maxLines = doc.lines;
  const sorted = [...diffs].sort((a, b) => a.line - b.line);
  const seenLines = new Set<number>();
  const builder = new RangeSetBuilder<GutterMarker>();

  for (const diff of sorted) {
    const ln = clampLine(diff.line, maxLines);
    if (seenLines.has(ln)) continue;
    seenLines.add(ln);
    const line = doc.line(ln);
    builder.add(line.from, line.from, new DiffGutterMarker(diff));
  }
  return builder.finish();
}

const overlayDecorationsField = StateField.define<DecorationSet>({
  create() {
    return Decoration.none;
  },
  update(value, tr) {
    for (const effect of tr.effects) {
      if (effect.is(setOverlaysEffect)) {
        return buildDecorations(tr.state, effect.value);
      }
    }
    return tr.docChanged ? value.map(tr.changes) : value;
  },
  provide: (f) => EditorView.decorations.from(f),
});

const diffGutterField = StateField.define<RangeSet<GutterMarker>>({
  create() {
    return new RangeSetBuilder<GutterMarker>().finish();
  },
  update(value, tr) {
    for (const effect of tr.effects) {
      if (effect.is(setOverlaysEffect)) {
        return buildDiffGutter(tr.state, effect.value.diffs);
      }
    }
    return tr.docChanged ? value.map(tr.changes) : value;
  },
});

function extractSymbolIdentifier(text: string): string {
  const match = text.trim().match(/[A-Za-z_][A-Za-z0-9_]*/);
  return match ? match[0] : "";
}

export function CodeViewer({
  file,
  location,
  pulses,
  replayEvent = null,
  agents = [],
  theme = "dark",
  onQuickAsk,
  reviews = [],
  focusedJobId = null,
  onCreateReview,
  diffs = {},
  worktreeDiffs = {},
  catalogEntries = [],
  onOpenFile,
  onGraphSymbol,
}: CodeViewerProps) {
  const { t } = useTranslation();
  const [quickOpenQuery, setQuickOpenQuery] = useState("");
  const rootRef = useRef<HTMLDivElement | null>(null);
  const editorWrapRef = useRef<HTMLDivElement | null>(null);
  const containerRef = useRef<HTMLDivElement | null>(null);
  const viewRef = useRef<EditorView | null>(null);
  const languageCompartmentRef = useRef(new Compartment());
  const themeCompartmentRef = useRef(new Compartment());
  const lastScrolledKeyRef = useRef<string | null>(null);
  const isPointerDownRef = useRef(false);

  const [selectionOverlay, setSelectionOverlay] =
    useState<SelectionOverlay | null>(null);
  const [reviewSelection, setReviewSelection] = useState<SelectionOverlay | null>(null);

  const activePath = file?.path ?? location?.path ?? "";
  const worktreePath = file?.worktree_path ?? null;
  const branchName = file?.branch_name ?? null;
  const fileReviews = useMemo(() => (reviews ?? []).filter((review) =>
    review.status === "open" && review.path === file?.path &&
    (review.worktree_path ?? null) === worktreePath &&
    (!review.branch_name || !branchName || review.branch_name === branchName)
  ), [reviews, file?.path, worktreePath, branchName]);
  const isMac =
    typeof navigator !== "undefined" &&
    /Mac|iPhone|iPad/.test(navigator.platform);
  const askShortcutHint = isMac ? "⌘K" : "Ctrl+K";
  const copyShortcutHint = isMac ? "⌘⇧C" : "Ctrl+Shift+C";

  const agentAvatarById = useMemo(() => {
    const map = new Map<string, string>();
    for (const agent of agents) {
      if (agent.avatar) {
        map.set(agent.id, agent.avatar);
      }
    }
    return map;
  }, [agents]);

  const agentStatusById = useMemo(() => {
    const map: Record<string, string> = {};
    for (const agent of agents) {
      map[agent.id] = agent.status;
    }
    return map;
  }, [agents]);

  const filePulses = useMemo(() => {
    if (!activePath) return [];
    const map = new Map<string, PulseCursor>();
    for (const p of file?.pulses ?? []) {
      if (p.path === activePath) {
        map.set(p.agent_id, {
          ...p,
          agent_avatar: p.agent_avatar ?? agentAvatarById.get(p.agent_id) ?? null,
        });
      }
    }
    for (const p of pulses) {
      if (
        p.path === activePath &&
        (!file?.worktree_path ||
          !p.worktree_path ||
          p.worktree_path === file.worktree_path)
      ) {
        map.set(p.agent_id, {
          ...p,
          agent_avatar: p.agent_avatar ?? agentAvatarById.get(p.agent_id) ?? null,
        });
      }
    }
    return Array.from(map.values());
  }, [activePath, file?.pulses, file?.worktree_path, pulses, agentAvatarById]);

  const fileNotes = useMemo(
    () =>
      (file?.notes ?? []).map((n) => ({
        ...n,
        agent_avatar: n.agent_avatar ?? agentAvatarById.get(n.agent_id) ?? null,
      })),
    [file?.notes, agentAvatarById],
  );
  const fileDiffs = file?.diffs ?? [];

  const getSelectionInfo = useCallback(
    (
      view: EditorView,
    ): { text: string; startLine: number; endLine: number; from: number; to: number } | null => {
      const sel = view.state.selection.main;
      if (sel.empty) return null;
      const text = view.state.sliceDoc(sel.from, sel.to);
      if (!text) return null;
      const startLine = view.state.doc.lineAt(sel.from).number;
      const endPos =
        sel.to > sel.from && view.state.doc.lineAt(sel.to).from === sel.to
          ? sel.to - 1
          : sel.to;
      const endLine = Math.max(
        startLine,
        view.state.doc.lineAt(endPos).number,
      );
      return { text, startLine, endLine, from: sel.from, to: sel.to };
    },
    [],
  );

  const syncSelectionOverlay = useCallback(
    (view: EditorView | null) => {
      if (!view || !editorWrapRef.current) {
        setSelectionOverlay(null);
        return;
      }
      const native = window.getSelection();
      const deleted = native?.anchorNode?.parentElement?.closest<HTMLElement>("[data-review-line]");
      const selectedDeletion = deleted && view.dom.contains(deleted) && native?.focusNode &&
        deleted.contains(native.focusNode) && native.toString().trim() && native.rangeCount > 0
        ? { text: native.toString(), line: Number(deleted.dataset.reviewLine), rect: native.getRangeAt(0).getBoundingClientRect() }
        : null;
      const code = getSelectionInfo(view);
      const info = selectedDeletion
        ? { text: selectedDeletion.text, startLine: selectedDeletion.line, endLine: selectedDeletion.line }
        : code;
      const coords = selectedDeletion?.rect ?? (code ? view.coordsAtPos(code.from) : null);
      const endCoords = selectedDeletion?.rect ?? (code ? view.coordsAtPos(code.to, -1) : null);
      const wrapRect = editorWrapRef.current.getBoundingClientRect();
      if (!info || !coords || wrapRect.width === 0 || wrapRect.height === 0) {
        setSelectionOverlay(null);
        return;
      }
      const aboveTop = coords.top - wrapRect.top - 42;
      const top =
        aboveTop >= 8
          ? aboveTop
          : Math.min(
              Math.max(8, wrapRect.height - 42),
              coords.bottom - wrapRect.top + 8,
            );
      const left = Math.min(
        Math.max(10, coords.left - wrapRect.left),
        Math.max(10, wrapRect.width - 360),
      );
      setSelectionOverlay({
        text: info.text,
        startLine: info.startLine,
        endLine: info.endLine,
        top,
        left,
        below: Math.max(8, Math.min(wrapRect.height - 46, (endCoords ?? coords).bottom - wrapRect.top + 8)),
      });
    },
    [getSelectionInfo],
  );

  const buildCodeCopyPayload = useCallback(
    (selectionOnly: boolean) => {
      if (!file || !activePath) return null;
      const view = viewRef.current;
      const sel = view ? getSelectionInfo(view) : null;

      if (sel) {
        const lineRef =
          sel.endLine > sel.startLine
            ? `${basename(activePath)}:${sel.startLine}-${sel.endLine}`
            : `${basename(activePath)}:${sel.startLine}`;
        return {
          formatted: formatCodeForAgent({
            path: activePath,
            startLine: sel.startLine,
            endLine: sel.endLine,
            code: sel.text,
            language: file.language,
            branch: file.branch_name ?? null,
            worktree: file.worktree_path ?? null,
          }),
          summary: lineRef,
        };
      }

      if (selectionOnly) return null;

      const allLines = file.content.split("\n");
      if (location && location.path === activePath) {
        const startLine = clampLine(location.start_line, allLines.length);
        const endLine = clampLine(
          Math.max(location.end_line, startLine),
          allLines.length,
        );
        const snippet = allLines.slice(startLine - 1, endLine).join("\n");
        const lineRef =
          endLine > startLine
            ? `${basename(activePath)}:${startLine}-${endLine}`
            : `${basename(activePath)}:${startLine}`;
        return {
          formatted: formatCodeForAgent({
            path: activePath,
            startLine,
            endLine,
            code: snippet,
            language: file.language,
            branch: file.branch_name ?? null,
            worktree: file.worktree_path ?? null,
          }),
          summary: lineRef,
        };
      }

      let startLine = 1;
      let endLine = allLines.length;
      if (view && allLines.length > 300) {
        const topLine = view.state.doc.lineAt(view.viewport.from).number;
        const bottomLine = view.state.doc.lineAt(view.viewport.to).number;
        startLine = Math.max(1, topLine);
        endLine = Math.max(startLine, Math.min(allLines.length, bottomLine));
      }
      const snippet = allLines.slice(startLine - 1, endLine).join("\n");
      return {
        formatted: formatCodeForAgent({
          path: activePath,
          startLine,
          endLine,
          code: snippet,
          language: file.language,
          branch: file.branch_name ?? null,
          worktree: file.worktree_path ?? null,
        }),
        summary: `${basename(activePath)}:${startLine}-${endLine}`,
      };
    },
    [file, activePath, location, getSelectionInfo],
  );

  const handleCopyCodeForAgent = useCallback(
    async (selectionOnly = false) => {
      const payload = buildCodeCopyPayload(selectionOnly);
      if (!payload) return false;
      return copyToClipboardForAgent(payload.formatted, payload.summary);
    },
    [buildCodeCopyPayload],
  );

  const handleCopyDiffForAgent = useCallback(async () => {
    if (!file || !activePath || fileDiffs.length === 0) return false;
    const allLines = file.content.split("\n");
    let minLine = Number.POSITIVE_INFINITY;
    let maxLine = 0;
    const enriched = fileDiffs.map((diff) => {
      if (diff.line < minLine) minLine = diff.line;
      if (diff.line > maxLine) maxLine = diff.line;
      const newText =
        diff.kind === "deleted"
          ? null
          : (allLines[clampLine(diff.line, allLines.length) - 1] ?? null);
      return {
        line: diff.line,
        kind: diff.kind,
        old_text: diff.old_text,
        new_text: newText,
      };
    });
    const formatted = formatDiffForAgent({
      path: activePath,
      startLine: Number.isFinite(minLine) ? minLine : null,
      endLine: maxLine > 0 ? maxLine : null,
      branch: file.branch_name ?? null,
      worktree: file.worktree_path ?? null,
      diffLines: enriched,
    });
    return copyToClipboardForAgent(
      formatted,
      `${basename(activePath)} diff`,
    );
  }, [file, activePath, fileDiffs]);

  const handleQuickAskSelection = useCallback(() => {
    if (!onQuickAsk || !activePath) return;
    const view = viewRef.current;
    const sel = view ? getSelectionInfo(view) : null;
    if (sel) {
      onQuickAsk({
        path: activePath,
        start_line: sel.startLine,
        end_line: sel.endLine,
        branch: file?.branch_name ?? null,
        snippet: sel.text,
      });
      return;
    }
    if (selectionOverlay) {
      onQuickAsk({
        path: activePath,
        start_line: selectionOverlay.startLine,
        end_line: selectionOverlay.endLine,
        branch: file?.branch_name ?? null,
        snippet: selectionOverlay.text,
      });
      return;
    }
    if (file && location && location.path === activePath) {
      const allLines = file.content.split("\n");
      const startLine = clampLine(location.start_line, allLines.length);
      const endLine = clampLine(
        Math.max(location.end_line, startLine),
        allLines.length,
      );
      onQuickAsk({
        path: activePath,
        start_line: startLine,
        end_line: endLine,
        branch: file.branch_name ?? null,
        snippet: allLines.slice(startLine - 1, endLine).join("\n"),
      });
    }
  }, [
    onQuickAsk,
    activePath,
    getSelectionInfo,
    selectionOverlay,
    file,
    location,
  ]);

  const buildCodeCopyPayloadRef = useRef(buildCodeCopyPayload);
  buildCodeCopyPayloadRef.current = buildCodeCopyPayload;
  const syncSelectionOverlayRef = useRef(syncSelectionOverlay);
  syncSelectionOverlayRef.current = syncSelectionOverlay;
  const handleCopyCodeRef = useRef(handleCopyCodeForAgent);
  handleCopyCodeRef.current = handleCopyCodeForAgent;
  const handleQuickAskRef = useRef(handleQuickAskSelection);
  handleQuickAskRef.current = handleQuickAskSelection;

  // Clear floating selection pill when switching files
  useEffect(() => {
    setSelectionOverlay(null);
    setReviewSelection(null);
  }, [activePath, worktreePath, branchName]);

  // Initialize CodeMirror 6 instance once when editor container mounts
  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    const langCompartment = languageCompartmentRef.current;
    const themeCompartment = themeCompartmentRef.current;
    const state = EditorState.create({
      doc: file?.content ?? "",
      extensions: [
        EditorState.readOnly.of(true),
        EditorView.editable.of(false),
        gutter({
          class: "cm-pine-diff-gutter",
          markers: (view) => view.state.field(diffGutterField),
        }),
        lineNumbers(),
        highlightActiveLineGutter(),
        highlightActiveLine(),
        themeCompartment.of(
          syntaxHighlighting(
            theme === "light" ? pineLightHighlightStyle : pineDarkHighlightStyle,
          ),
        ),
        langCompartment.of(
          resolveLanguageExtension(activePath, file?.language),
        ),
        overlayDecorationsField,
        diffGutterField,
        EditorView.updateListener.of((update) => {
          if (
            update.selectionSet ||
            update.docChanged ||
            update.geometryChanged
          ) {
            if (!isPointerDownRef.current) {
              syncSelectionOverlayRef.current(update.view);
            }
          }
        }),
        EditorView.domEventHandlers({
          copy: (event, view) => {
            if (
              !isAgentCopyDefaultEnabled() ||
              isEditableElement(document.activeElement)
            ) {
              return false;
            }
            if (view.state.selection.main.empty) {
              return false;
            }
            const payload = buildCodeCopyPayloadRef.current(true);
            if (!payload) return false;
            event.preventDefault();
            event.clipboardData?.setData("text/plain", payload.formatted);
            void copyToClipboardForAgent(payload.formatted, payload.summary);
            return true;
          },
        }),
      ],
    });

    const view = new EditorView({
      state,
      parent: container,
    });
    viewRef.current = view;

    const onScroll = () => {
      syncSelectionOverlayRef.current(view);
    };
    const onWindowMouseUp = () => {
      if (!isPointerDownRef.current) return;
      isPointerDownRef.current = false;
      requestAnimationFrame(() => {
        syncSelectionOverlayRef.current(viewRef.current);
      });
    };
    view.scrollDOM.addEventListener("scroll", onScroll, { passive: true });
    window.addEventListener("mouseup", onWindowMouseUp);

    return () => {
      view.scrollDOM.removeEventListener("scroll", onScroll);
      window.removeEventListener("mouseup", onWindowMouseUp);
      view.destroy();
      viewRef.current = null;
    };
    // Mount once for the lifetime of the CodeMirror container
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [Boolean(file)]);

  // Global keyboard shortcuts scoped to CodeViewer focus or active CM selection
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (isEditableElement(event.target)) return;
      if (!(event.metaKey || event.ctrlKey) || event.altKey) return;

      const view = viewRef.current;
      const hasCmSelection = Boolean(
        view && !view.state.selection.main.empty,
      );
      const rootHasFocus = Boolean(
        rootRef.current &&
          document.activeElement &&
          rootRef.current.contains(document.activeElement),
      );
      if (!rootHasFocus && !hasCmSelection) return;

      const key = event.key.toLowerCase();
      if (key === "c" && event.shiftKey) {
        event.preventDefault();
        void handleCopyCodeRef.current(false);
        return;
      }

      if (key === "c" && !event.shiftKey && hasCmSelection) {
        if (!isAgentCopyDefaultEnabled()) return;
        event.preventDefault();
        void handleCopyCodeRef.current(true);
        return;
      }

      if (key === "k" && !event.shiftKey && onQuickAsk) {
        event.preventDefault();
        handleQuickAskRef.current();
      }
    };

    const onAgentCopyEvent = (event: Event) => {
      const view = viewRef.current;
      const hasCmSelection = Boolean(
        view && !view.state.selection.main.empty,
      );
      const rootHasFocus = Boolean(
        rootRef.current &&
          document.activeElement &&
          rootRef.current.contains(document.activeElement),
      );
      if (!rootHasFocus && !hasCmSelection) return;
      event.preventDefault();
      void handleCopyCodeRef.current(false);
    };

    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("pineburst:agent-copy", onAgentCopyEvent);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("pineburst:agent-copy", onAgentCopyEvent);
    };
  }, [onQuickAsk]);

  // Switch CodeMirror syntax highlight style dynamically without resetting document/scroll
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({
      effects: themeCompartmentRef.current.reconfigure(
        syntaxHighlighting(
          theme === "light" ? pineLightHighlightStyle : pineDarkHighlightStyle,
        ),
      ),
    });
  }, [theme]);

  // Update document content, language, and decorations
  useEffect(() => {
    const view = viewRef.current;
    if (!view || !file) return;

    const currentDoc = view.state.doc.toString();
    const docChanged = currentDoc !== file.content;

    const overlayPayload: OverlayPayload = {
      location,
      replayEvent,
      activePath: file.path,
      pulses: filePulses,
      notes: fileNotes,
      diffs: fileDiffs,
      readingLabel: t("hub.statusReading"),
      editingLabel: t("hub.statusEditing"),
      agentStatusById,
      reviews: fileReviews,
      reviewLabel: t("review.open"),
    };

    view.dispatch({
      changes: docChanged
        ? { from: 0, to: view.state.doc.length, insert: file.content }
        : undefined,
      effects: [
        languageCompartmentRef.current.reconfigure(
          resolveLanguageExtension(file.path, file.language),
        ),
        setOverlaysEffect.of(overlayPayload),
      ],
    });
  }, [
    file,
    location,
    replayEvent,
    filePulses,
    fileNotes,
    fileDiffs,
    agentStatusById,
    fileReviews,
    t,
  ]);

  // Smooth-scroll to activeLocation or replayEvent when opened or jumped
  useEffect(() => {
    const view = viewRef.current;
    if (!view || !file) return;

    const target =
      replayEvent && replayEvent.path === file.path
        ? {
            path: replayEvent.path,
            start_line: replayEvent.start_line,
            end_line: replayEvent.end_line,
            key: `replay:${replayEvent.id}:${replayEvent.timestamp}`,
          }
        : location && location.path === file.path
          ? {
              path: location.path,
              start_line: location.start_line,
              end_line: location.end_line,
              key: `loc:${location.path}:${location.start_line}:${location.end_line}:${location.opened_at}`,
            }
          : null;

    if (!target) return;
    if (lastScrolledKeyRef.current === target.key) return;
    lastScrolledKeyRef.current = target.key;

    const targetLineNum = clampLine(target.start_line, view.state.doc.lines);
    const targetLine = view.state.doc.line(targetLineNum);

    requestAnimationFrame(() => {
      const currentView = viewRef.current;
      if (!currentView) return;
      try {
        const block = currentView.lineBlockAt(targetLine.from);
        const top = Math.max(
          0,
          block.top - currentView.scrollDOM.clientHeight * 0.28,
        );
        currentView.scrollDOM.scrollTo({ top, behavior: "smooth" });
      } catch {
        currentView.dispatch({
          effects: EditorView.scrollIntoView(targetLine.from, { y: "center" }),
        });
      }
    });
  }, [file, location, replayEvent]);

  const changedFiles = useMemo(() => {
    const items: Array<{ path: string; diffCount: number; worktreePath?: string }> = [];
    const seen = new Set<string>();
    for (const [path, list] of Object.entries(diffs)) {
      if (list.length > 0 && !seen.has(path)) {
        seen.add(path);
        items.push({ path, diffCount: list.length });
      }
    }
    for (const [wtPath, fileMap] of Object.entries(worktreeDiffs)) {
      for (const [path, list] of Object.entries(fileMap)) {
        if (list.length > 0 && !seen.has(`${wtPath}::${path}`)) {
          seen.add(`${wtPath}::${path}`);
          items.push({ path, diffCount: list.length, worktreePath: wtPath });
        }
      }
    }
    return items;
  }, [diffs, worktreeDiffs]);

  const activeChangedIdx = useMemo(() => {
    if (!activePath) return -1;
    return changedFiles.findIndex(
      (item) =>
        item.path === activePath &&
        (!item.worktreePath || item.worktreePath === file?.worktree_path),
    );
  }, [changedFiles, activePath, file?.worktree_path]);

  const openReviews = useMemo(
    () => reviews.filter((r) => r.status === "open"),
    [reviews],
  );

  const filteredCatalog = useMemo(() => {
    const q = quickOpenQuery.trim().toLowerCase();
    const list = q
      ? catalogEntries.filter(
          (entry) =>
            entry.path.toLowerCase().includes(q) ||
            entry.symbols.some((s) => s.toLowerCase().includes(q)),
        )
      : catalogEntries;
    return list.slice(0, 12);
  }, [catalogEntries, quickOpenQuery]);

  const handleCopyReviewFixPrompt = useCallback(async () => {
    if (openReviews.length === 0) return;
    const lines = openReviews.map(
      (r) => `- [${r.id}] ${r.path}:${r.start_line}-${r.end_line}: ${r.comment}`,
    );
    const prompt = [
      "Please pull and resolve the open Pineburst inline reviews (`pine_review_pull` -> apply fixes -> `pine_review_resolve`):",
      ...lines,
    ].join("\n");
    await copyToClipboardForAgent(prompt, `${openReviews.length} open review(s)`);
  }, [openReviews]);

  if (!file && !location) {
    return (
      <div className="flex h-full flex-col items-center justify-center overflow-y-auto bg-[var(--pb-bg)] px-6 py-8">
        <div className="w-full max-w-lg space-y-4">
          <div className="flex flex-col items-center text-center">
            <div className="mb-3 flex h-12 w-12 items-center justify-center rounded-2xl border border-[var(--pb-border)] bg-[var(--pb-surface)] shadow-[var(--pb-shadow-sm)]">
              <PineappleMascot expression="standby" size={30} />
            </div>
            <p className="text-sm font-semibold tracking-tight text-[var(--pb-text)]">
              {t("code.noFileOpen")}
            </p>
            <p className="mt-1 max-w-md text-xs leading-relaxed text-[var(--pb-text-muted)]">
              {t("code.selectAgentOrFile")}
            </p>
          </div>

          {onOpenFile && (
            <div className="space-y-3 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-3 shadow-[var(--pb-shadow-sm)]">
              {changedFiles.length > 0 && (
                <div className="space-y-1.5">
                  <div className="flex items-center justify-between gap-2">
                    <span className="inline-flex items-center gap-1.5 text-[11px] font-semibold text-[var(--pb-warning)]">
                      <GitCompare className="h-3.5 w-3.5" />
                      Changed Files ({changedFiles.length})
                    </span>
                    <button
                      type="button"
                      onClick={() =>
                        onOpenFile(
                          changedFiles[0].path,
                          changedFiles[0].worktreePath,
                        )
                      }
                      className="rounded-md bg-[var(--pb-accent-soft)] px-2 py-0.5 text-[11px] font-medium text-[var(--pb-accent)] hover:bg-[var(--pb-accent)]/20"
                    >
                      Review {changedFiles.length} changed file
                      {changedFiles.length === 1 ? "" : "s"}
                    </button>
                  </div>
                  <div className="max-h-36 space-y-1 overflow-y-auto">
                    {changedFiles.map((item) => (
                      <button
                        key={`${item.worktreePath ?? "root"}::${item.path}`}
                        type="button"
                        onClick={() => onOpenFile(item.path, item.worktreePath)}
                        className="flex w-full items-center justify-between gap-2 rounded-lg px-2 py-1 text-left font-mono text-[11px] text-[var(--pb-text)] transition-colors hover:bg-[var(--pb-hover)]"
                      >
                        <span className="truncate">{item.path}</span>
                        <span className="shrink-0 rounded bg-[var(--pb-warning-soft)] px-1.5 py-0.2 text-[10px] tabular-nums text-[var(--pb-warning)]">
                          {item.diffCount}
                        </span>
                      </button>
                    ))}
                  </div>
                </div>
              )}

              <div className="space-y-1.5">
                <div className="relative flex items-center">
                  <Search className="pointer-events-none absolute left-2.5 h-3.5 w-3.5 text-[var(--pb-text-faint)]" />
                  <input
                    type="text"
                    value={quickOpenQuery}
                    onChange={(e) => setQuickOpenQuery(e.target.value)}
                    placeholder="Quick Open file or symbol from catalog..."
                    className="h-8 w-full rounded-lg border border-[var(--pb-border)] bg-[var(--pb-bg)] pr-2.5 pl-8 font-mono text-[11.5px] text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-border-strong)] focus:outline-none"
                  />
                </div>
                {filteredCatalog.length > 0 && (
                  <div className="max-h-44 space-y-0.5 overflow-y-auto">
                    {filteredCatalog.map((entry) => (
                      <button
                        key={entry.path}
                        type="button"
                        onClick={() => onOpenFile(entry.path)}
                        className="flex w-full items-center justify-between gap-2 rounded-lg px-2 py-1 text-left transition-colors hover:bg-[var(--pb-hover)]"
                      >
                        <span className="flex min-w-0 items-center gap-1.5 font-mono text-[11px] text-[var(--pb-text)]">
                          <FileCode2 className="h-3 w-3 shrink-0 text-[var(--pb-text-faint)]" />
                          <span className="truncate">{entry.path}</span>
                        </span>
                        {entry.symbols.length > 0 && (
                          <span className="shrink-0 truncate max-w-[140px] font-mono text-[10px] text-[var(--pb-text-faint)]">
                            {entry.symbols.slice(0, 3).join(", ")}
                          </span>
                        )}
                      </button>
                    ))}
                  </div>
                )}
              </div>
            </div>
          )}

          <p className="flex items-center justify-center gap-1.5 text-[11px] text-[var(--pb-text-faint)]">
            <code className="rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10.5px] text-[var(--pb-text-muted)]">
              pine_open
            </code>
            <span>·</span>
            <code className="rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10.5px] text-[var(--pb-text-muted)]">
              POST /pulse
            </code>
          </p>
        </div>
      </div>
    );
  }

  return (
    <div
      ref={rootRef}
      tabIndex={-1}
      className="flex h-full min-h-0 flex-col bg-[var(--pb-bg)] focus:outline-none"
    >
      {/* Slim contextual metadata strip */}
      <div className="flex min-h-[32px] shrink-0 items-center justify-between gap-2 border-b border-[var(--pb-border)] bg-[var(--pb-surface)] px-3 py-1 text-[11px] text-[var(--pb-text-muted)]">
        <div className="flex min-w-0 items-center gap-3 overflow-x-auto">
          <span className="font-mono text-[10.5px] font-medium tracking-wide text-[var(--pb-text-muted)]">
            {file?.language ? file.language.toUpperCase() : "TEXT"}
          </span>

          {(file?.branch_name || file?.worktree_path) && (
            <span
              className="inline-flex shrink-0 items-center gap-1 rounded-md bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10.5px] text-[var(--pb-text-muted)]"
              title={
                file.worktree_path
                  ? `Worktree: ${file.worktree_path}${file.branch_name ? ` (${file.branch_name})` : ""}`
                  : `Branch: ${file.branch_name}`
              }
            >
              <GitBranch className="h-3 w-3 shrink-0 text-[var(--pb-text-faint)]" />
              <span>
                {file.branch_name ?? basename(file.worktree_path!)}
              </span>
              {file.worktree_path && file.branch_name && (
                <span className="text-[var(--pb-text-faint)]">
                  · {basename(file.worktree_path)}
                </span>
              )}
            </span>
          )}

          {replayEvent && replayEvent.path === activePath && (
            <span className="inline-flex shrink-0 items-center gap-1 rounded-md bg-[var(--pb-accent-soft)] px-1.5 py-0.5 font-mono text-[10.5px] tabular-nums text-[var(--pb-accent)]">
              Replay L{replayEvent.start_line}
              {replayEvent.end_line > replayEvent.start_line
                ? `–${replayEvent.end_line}`
                : ""}
            </span>
          )}

          {filePulses.length > 0 && (
            <span className="inline-flex shrink-0 items-center gap-1.5 tabular-nums text-[var(--pb-text-muted)]">
              <Radio className="h-3 w-3 text-[var(--pb-accent)]" />
              {filePulses.length} active pulse
              {filePulses.length === 1 ? "" : "s"}
            </span>
          )}

          {fileNotes.length > 0 && (
            <span className="inline-flex shrink-0 items-center gap-1 tabular-nums text-[var(--pb-accent)]">
              <MessageSquareText className="h-3 w-3" />
              {fileNotes.length} {t("code.inlineNotes")}
            </span>
          )}

          {fileDiffs.length > 0 && (
            <span className="inline-flex shrink-0 items-center gap-1 tabular-nums text-[var(--pb-warning)]">
              <GitCompare className="h-3 w-3" />
              {fileDiffs.length} diff{fileDiffs.length === 1 ? "" : "s"}
            </span>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {onOpenFile && changedFiles.length > 0 && (
            <div className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-elevated)] px-1 py-0.5">
              <button
                type="button"
                aria-label="Previous changed file"
                onClick={() => {
                  const prevIdx =
                    activeChangedIdx <= 0
                      ? changedFiles.length - 1
                      : activeChangedIdx - 1;
                  const target = changedFiles[prevIdx];
                  onOpenFile(target.path, target.worktreePath);
                }}
                className="rounded p-0.5 text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
              >
                <ChevronLeft className="h-3 w-3" />
              </button>
              <select
                aria-label="Changed files"
                value={
                  activeChangedIdx >= 0
                    ? String(activeChangedIdx)
                    : ""
                }
                onChange={(e) => {
                  const idx = Number(e.target.value);
                  const target = changedFiles[idx];
                  if (target) onOpenFile(target.path, target.worktreePath);
                }}
                className="max-w-[140px] bg-transparent font-mono text-[10.5px] text-[var(--pb-text)] focus:outline-none"
              >
                {activeChangedIdx < 0 && (
                  <option value="">
                    {changedFiles.length} changed
                  </option>
                )}
                {changedFiles.map((item, idx) => (
                  <option
                    key={`${item.worktreePath ?? "root"}::${item.path}`}
                    value={String(idx)}
                  >
                    {idx + 1}/{changedFiles.length} {basename(item.path)} ({item.diffCount})
                  </option>
                ))}
              </select>
              <button
                type="button"
                aria-label="Next changed file"
                onClick={() => {
                  const nextIdx =
                    activeChangedIdx < 0 || activeChangedIdx >= changedFiles.length - 1
                      ? 0
                      : activeChangedIdx + 1;
                  const target = changedFiles[nextIdx];
                  onOpenFile(target.path, target.worktreePath);
                }}
                className="rounded p-0.5 text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
              >
                <ChevronRight className="h-3 w-3" />
              </button>
            </div>
          )}

          {openReviews.length > 0 && (
            <button
              type="button"
              onClick={() => void handleCopyReviewFixPrompt()}
              title="Copy open reviews prompt for agent (pine_review_pull -> fix -> pine_review_resolve)"
              className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-accent)]/30 bg-[var(--pb-accent-soft)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-accent)] transition-all hover:bg-[var(--pb-accent)]/20 active:scale-95"
            >
              <MessageSquareText className="h-3 w-3" />
              <span>
                {openReviews.length} {t("review.open")} · Copy Prompt
              </span>
            </button>
          )}

          {file && (
            <button
              type="button"
              onClick={() => void handleCopyCodeForAgent(false)}
              title={`${t("code.copySelection")} (${copyShortcutHint})`}
              className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-elevated)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-text-muted)] shadow-[var(--pb-shadow-sm)] transition-all hover:border-[var(--pb-border-strong)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
            >
              <Copy className="h-3 w-3" />
              <span>{t("copy.forAgent")}</span>
            </button>
          )}

          {file?.worktree_path && fileDiffs.length > 0 && (
            <WorktreeActions key={file.worktree_path} path={file.worktree_path} />
          )}
          {file && fileDiffs.length > 0 && (
            <button
              type="button"
              onClick={() => void handleCopyDiffForAgent()}
              title={t("code.copyDiff")}
              className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-warning)]/30 bg-[var(--pb-warning-soft)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-warning)] transition-all hover:bg-[var(--pb-warning)]/20 active:scale-95"
            >
              <GitCompare className="h-3 w-3" />
              <span>{t("code.copyDiff")}</span>
            </button>
          )}

          <span className="font-mono text-[10.5px] text-[var(--pb-text-faint)]">
            {t("code.readOnly")}
          </span>
        </div>
      </div>

      {file ? (
        <div
          ref={editorWrapRef}
          onMouseDown={() => {
            isPointerDownRef.current = true;
          }}
          className="relative min-h-0 flex-1"
        >
          <div ref={containerRef} className="pine-cm-wrapper h-full w-full" />

          {selectionOverlay && !reviewSelection && (
            <div
              role="toolbar"
              aria-label={t("code.title")}
              onMouseDown={(e) => {
                // Keep CodeMirror selection intact when clicking toolbar actions.
                e.preventDefault();
                e.stopPropagation();
              }}
              style={{
                top: selectionOverlay.top,
                left: selectionOverlay.left,
              }}
              className="absolute z-30 flex items-center gap-1 rounded-xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)]/95 p-1 shadow-[var(--pb-shadow-md)] backdrop-blur-sm"
            >
              <span className="px-1.5 font-mono text-[10px] tabular-nums text-[var(--pb-text-faint)]">
                {t("code.linesRange", {
                  start: selectionOverlay.startLine,
                  end: selectionOverlay.endLine,
                })}
              </span>
              <div className="h-3.5 w-px bg-[var(--pb-border)]" />
              <button
                type="button"
                onClick={handleQuickAskSelection}
                title={`${t("code.askAboutSelection")} (${askShortcutHint})`}
                className="inline-flex items-center gap-1 rounded-lg bg-[var(--pb-accent-soft)] px-2 py-1 text-[11px] font-medium text-[var(--pb-accent)] transition-all hover:bg-[var(--pb-accent)]/20 active:scale-95"
              >
                <Sparkles className="h-3 w-3" />
                <span>{t("ask.send")}</span>
                <kbd className="rounded bg-[var(--pb-elevated)]/80 px-1 py-0.2 font-mono text-[9.5px] text-[var(--pb-text-muted)]">
                  {askShortcutHint}
                </kbd>
              </button>
              <button
                type="button"
                onClick={() => void handleCopyCodeForAgent(true)}
                title={`${t("copy.forAgent")} (${copyShortcutHint})`}
                className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-surface)] px-2 py-1 text-[11px] font-medium text-[var(--pb-text)] transition-all hover:bg-[var(--pb-hover)] active:scale-95"
              >
                <Copy className="h-3 w-3" />
                <span>{t("copy.forAgent")}</span>
                <kbd className="rounded bg-[var(--pb-subtle)] px-1 py-0.2 font-mono text-[9.5px] text-[var(--pb-text-faint)]">
                  {copyShortcutHint}
                </kbd>
              </button>
              {onCreateReview && (
                <button type="button" onClick={() => setReviewSelection(selectionOverlay)}
                  className="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-[11px] font-medium text-[var(--pb-accent)] hover:bg-[var(--pb-hover)]">
                  <MessageSquarePlus className="h-3 w-3" /> {t("review.add")}
                </button>
              )}
              {onGraphSymbol && extractSymbolIdentifier(selectionOverlay.text) && (
                <button
                  type="button"
                  onClick={() => {
                    const sym = extractSymbolIdentifier(selectionOverlay.text);
                    if (sym && file) {
                      onGraphSymbol(file.path, sym);
                    }
                  }}
                  className="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-[11px] font-medium text-[var(--pb-text)] hover:bg-[var(--pb-hover)]"
                >
                  <GitBranch className="h-3 w-3" /> {t("branch.title")}
                </button>
              )}
            </div>
          )}
          {reviewSelection && onCreateReview && (
            <ReviewPopover selection={reviewSelection}
              onClose={() => { setReviewSelection(null); setSelectionOverlay(null); }}
              onSubmit={(comment) => onCreateReview({
                path: file.path,
                start_line: reviewSelection.startLine,
                end_line: reviewSelection.endLine,
                snippet: reviewSelection.text,
                comment,
                branch_name: branchName,
                worktree_path: worktreePath,
                job_id: focusedJobId ?? null,
              })}
            />
          )}
        </div>
      ) : (
        <div className="flex flex-1 items-center justify-center font-mono text-xs text-[var(--pb-text-faint)]">
          {t("common.loading")} {location?.path}
        </div>
      )}
    </div>
  );
}

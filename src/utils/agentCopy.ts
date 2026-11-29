import { useCallback, useSyncExternalStore } from "react";
import type { BoardMessage, BranchNode, LineDiff } from "../types/pineburst";

const AGENT_COPY_DEFAULT_STORAGE_KEY = "pineburst-agent-copy-default";
const TOAST_AUTO_DISMISS_MS = 2600;

export interface CopyToastState {
  id: number;
  target: string;
  createdAt: number;
}

let currentToast: CopyToastState | null = null;
let toastCounter = 0;
let toastTimer: ReturnType<typeof setTimeout> | null = null;
const toastListeners = new Set<() => void>();

function notifyToastListeners(): void {
  for (const listener of toastListeners) {
    listener();
  }
}

function subscribeToast(listener: () => void): () => void {
  toastListeners.add(listener);
  return () => {
    toastListeners.delete(listener);
  };
}

function getToastSnapshot(): CopyToastState | null {
  return currentToast;
}

export function dismissCopyToast(): void {
  if (toastTimer !== null) {
    clearTimeout(toastTimer);
    toastTimer = null;
  }
  if (currentToast !== null) {
    currentToast = null;
    notifyToastListeners();
  }
}

function showCopyToast(targetSummary: string): void {
  if (toastTimer !== null) {
    clearTimeout(toastTimer);
    toastTimer = null;
  }
  toastCounter += 1;
  currentToast = {
    id: toastCounter,
    target: targetSummary.trim() || "Snippet",
    createdAt: Date.now(),
  };
  notifyToastListeners();

  if (typeof window !== "undefined") {
    toastTimer = setTimeout(() => {
      toastTimer = null;
      currentToast = null;
      notifyToastListeners();
    }, TOAST_AUTO_DISMISS_MS);
  }
}

export function useCopyToast(): CopyToastState | null {
  return useSyncExternalStore(
    subscribeToast,
    getToastSnapshot,
    getToastSnapshot,
  );
}

const agentCopyDefaultListeners = new Set<() => void>();

function notifyAgentCopyDefaultListeners(): void {
  for (const listener of agentCopyDefaultListeners) {
    listener();
  }
}

function subscribeAgentCopyDefault(listener: () => void): () => void {
  agentCopyDefaultListeners.add(listener);
  if (typeof window !== "undefined") {
    const onStorage = (event: StorageEvent) => {
      if (event.key === AGENT_COPY_DEFAULT_STORAGE_KEY) {
        listener();
      }
    };
    window.addEventListener("storage", onStorage);
    return () => {
      agentCopyDefaultListeners.delete(listener);
      window.removeEventListener("storage", onStorage);
    };
  }
  return () => {
    agentCopyDefaultListeners.delete(listener);
  };
}

export function isAgentCopyDefaultEnabled(): boolean {
  if (typeof window === "undefined" || !window.localStorage) {
    return true;
  }
  try {
    const raw = window.localStorage.getItem(AGENT_COPY_DEFAULT_STORAGE_KEY);
    if (raw === null) return true;
    return raw !== "false";
  } catch {
    return true;
  }
}

export function setAgentCopyDefaultEnabled(enabled: boolean): void {
  if (typeof window !== "undefined" && window.localStorage) {
    try {
      window.localStorage.setItem(
        AGENT_COPY_DEFAULT_STORAGE_KEY,
        enabled ? "true" : "false",
      );
    } catch {
      // Ignore storage write errors in restricted webviews.
    }
  }
  notifyAgentCopyDefaultListeners();
}

export function useAgentCopyDefault(): [boolean, (enabled: boolean) => void] {
  const enabled = useSyncExternalStore(
    subscribeAgentCopyDefault,
    isAgentCopyDefaultEnabled,
    () => true,
  );
  const setEnabled = useCallback((next: boolean) => {
    setAgentCopyDefaultEnabled(next);
  }, []);
  return [enabled, setEnabled];
}

function pickFence(content: string): string {
  return content.includes("```") ? "````" : "```";
}

function formatLineRef(
  path: string,
  startLine?: number | null,
  endLine?: number | null,
): string {
  const cleanPath = path.trim() || "<unknown>";
  const start =
    typeof startLine === "number" && Number.isFinite(startLine) && startLine > 0
      ? Math.floor(startLine)
      : null;
  const end =
    typeof endLine === "number" && Number.isFinite(endLine) && endLine > 0
      ? Math.floor(endLine)
      : null;

  if (start !== null && end !== null && end > start) {
    return `@${cleanPath}:${start}-${end}`;
  }
  if (start !== null) {
    return `@${cleanPath}:${start}`;
  }
  return `@${cleanPath}`;
}

function formatLocationContextSuffix(
  branch?: string | null,
  worktree?: string | null,
): string {
  const parts: string[] = [];
  if (branch && branch.trim()) {
    parts.push(`branch: ${branch.trim()}`);
  }
  if (worktree && worktree.trim()) {
    parts.push(`worktree: ${worktree.trim()}`);
  }
  return parts.length > 0 ? ` (${parts.join(", ")})` : "";
}

export interface FormatCodeForAgentInput {
  path: string;
  startLine: number;
  endLine: number;
  code: string;
  language?: string | null;
  branch?: string | null;
  worktree?: string | null;
}

export function formatCodeForAgent({
  path,
  startLine,
  endLine,
  code,
  language,
  branch,
  worktree,
}: FormatCodeForAgentInput): string {
  const header = `${formatLineRef(path, startLine, endLine)}${formatLocationContextSuffix(branch, worktree)}`;
  const lang = language?.trim() || "";
  const fence = pickFence(code);
  return `${header}\n${fence}${lang}\n${code.replace(/\n$/, "")}\n${fence}`;
}

export type DiffLineEntry =
  | string
  | LineDiff
  | {
      line: number;
      kind: string;
      old_text?: string | null;
      new_text?: string | null;
    };

export interface FormatDiffForAgentInput {
  path: string;
  startLine?: number | null;
  endLine?: number | null;
  branch?: string | null;
  worktree?: string | null;
  diffLines: DiffLineEntry[] | string;
}

export function formatDiffForAgent({
  path,
  startLine,
  endLine,
  branch,
  worktree,
  diffLines,
}: FormatDiffForAgentInput): string {
  const header = `${formatLineRef(path, startLine, endLine)}${formatLocationContextSuffix(branch, worktree)}`;
  let body: string;

  if (typeof diffLines === "string") {
    body = diffLines.trimEnd();
  } else {
    body = diffLines
      .map((entry) => {
        if (typeof entry === "string") {
          return entry;
        }
        const newText =
          "new_text" in entry && typeof entry.new_text === "string"
            ? entry.new_text
            : null;
        if (entry.kind === "deleted") {
          return `- L${entry.line}: ${entry.old_text ?? ""}`.trimEnd();
        }
        if (entry.kind === "modified") {
          const oldLine = `- L${entry.line}: ${entry.old_text ?? ""}`.trimEnd();
          const newLine = `+ L${entry.line}: ${newText ?? "(modified)"}`.trimEnd();
          return `${oldLine}\n${newLine}`;
        }
        return `+ L${entry.line}: ${newText ?? entry.old_text ?? ""}`.trimEnd();
      })
      .join("\n");
  }

  const fence = pickFence(body);
  return `${header}\n${fence}diff\n${body}\n${fence}`;
}

export type BranchRefLike =
  | string
  | Pick<BranchNode, "label" | "kind" | "path" | "start_line" | "end_line">;

export interface FormatBranchNodeForAgentInput {
  node: Pick<BranchNode, "label" | "kind" | "path" | "start_line" | "end_line"> & {
    arch_status?: string | null;
  };
  callers: BranchRefLike[];
  callees: BranchRefLike[];
}

function formatBranchRefItem(item: BranchRefLike): string {
  if (typeof item === "string") {
    return `- ${item}`;
  }
  const ref = formatLineRef(item.path, item.start_line, item.end_line);
  return `- ${item.label} (${item.kind}) ${ref}`;
}

export function formatBranchNodeForAgent({
  node,
  callers,
  callees,
}: FormatBranchNodeForAgentInput): string {
  const lines: string[] = [
    `Symbol: ${node.label} (${node.kind})`,
    `Defined: ${formatLineRef(node.path, node.start_line, node.end_line)}`,
  ];
  if (node.arch_status) {
    lines.push(`Architecture Status: ${node.arch_status}`);
  }
  lines.push("Callers:");
  if (callers.length === 0) {
    lines.push("- (none)");
  } else {
    for (const caller of callers) {
      lines.push(formatBranchRefItem(caller));
    }
  }
  lines.push("Callees:");
  if (callees.length === 0) {
    lines.push("- (none)");
  } else {
    for (const callee of callees) {
      lines.push(formatBranchRefItem(callee));
    }
  }
  return lines.join("\n");
}

export interface FormatStreamForAgentInput {
  command: string;
  exitCode: number | null | undefined;
  status: string;
  output: string;
  cwd?: string | null;
}

export function formatStreamForAgent({
  command,
  exitCode,
  status,
  output,
  cwd,
}: FormatStreamForAgentInput): string {
  const statusTag =
    status === "success" || exitCode === 0
      ? `${status} (Verified ✓)`
      : status === "failed" || (typeof exitCode === "number" && exitCode !== 0)
        ? `${status} (Failed ✗)`
        : status;

  const lines: string[] = [`Command: ${command}`];
  if (cwd && cwd.trim()) {
    lines.push(`CWD: ${cwd.trim()}`);
  }
  lines.push(`Status: ${statusTag}`);
  lines.push(
    `Exit Code: ${typeof exitCode === "number" && Number.isFinite(exitCode) ? exitCode : "N/A"}`,
  );

  const trimmedOutput = output.trimEnd();
  if (trimmedOutput) {
    const fence = pickFence(trimmedOutput);
    lines.push(`${fence}text\n${trimmedOutput}\n${fence}`);
  }
  return lines.join("\n");
}

function asNonEmptyString(value: unknown): string | null {
  return typeof value === "string" && value.trim().length > 0
    ? value.trim()
    : null;
}

export function formatBoardMessageForAgent(msg: BoardMessage): string {
  const sender = msg.from_agent_name?.trim() || msg.from_agent;
  const meta = msg.metadata;

  if (meta && typeof meta === "object" && meta.kind === "worker_evidence") {
    const workerId = asNonEmptyString(meta.worker_id) ?? sender;
    const tier = asNonEmptyString(meta.tier);
    const verified = Boolean(meta.verified);
    const verifyRan = Boolean(meta.verify_ran);
    const verifyCmd = asNonEmptyString(meta.verify_cmd);
    const exitCode =
      typeof meta.verify_exit_code === "number" &&
      Number.isFinite(meta.verify_exit_code)
        ? meta.verify_exit_code
        : null;
    const branchName = asNonEmptyString(meta.branch_name);
    const worktreePath = asNonEmptyString(meta.worktree_path);
    const verifyOutput = asNonEmptyString(meta.verify_output);
    const changedFiles = Array.isArray(meta.changed_files)
      ? meta.changed_files.filter(
          (f): f is string => typeof f === "string" && f.trim().length > 0,
        )
      : [];

    const badge = verified
      ? "Verified ✓"
      : verifyRan
        ? "Failed ✗"
        : "Completed";

    const lines: string[] = [
      `Worker Evidence · ${workerId}${tier ? ` [${tier}]` : ""} — ${badge}`,
    ];
    if (branchName || worktreePath) {
      const ctxParts: string[] = [];
      if (branchName) ctxParts.push(`branch: ${branchName}`);
      if (worktreePath) ctxParts.push(`worktree: ${worktreePath}`);
      lines.push(ctxParts.join(" | "));
    }
    if (msg.related_path) {
      lines.push(`Primary File: ${formatLineRef(msg.related_path)}`);
    }
    if (verifyCmd) {
      lines.push(`Command: ${verifyCmd}`);
    }
    if (exitCode !== null) {
      lines.push(`Exit Code: ${exitCode}`);
    }
    if (meta.diff_stat && typeof meta.diff_stat === "object") {
      const stat = meta.diff_stat as Record<string, unknown>;
      const files =
        typeof stat.files_changed === "number" ? stat.files_changed : 0;
      const ins = typeof stat.insertions === "number" ? stat.insertions : 0;
      const del = typeof stat.deletions === "number" ? stat.deletions : 0;
      const blast = Boolean(stat.blast_radius_warning);
      lines.push(
        `Diff: +${ins} / -${del} (${files} files)${blast ? " [Blast Radius Warning]" : ""}`,
      );
    }
    if (changedFiles.length > 0) {
      lines.push(
        `Changed Files: ${changedFiles.map((f) => `@${f}`).join(", ")}`,
      );
    }
    if (msg.content.trim()) {
      lines.push("", msg.content.trim());
    }
    if (verifyOutput) {
      const fence = pickFence(verifyOutput);
      lines.push("", `Verify Output:\n${fence}text\n${verifyOutput}\n${fence}`);
    }
    return lines.join("\n");
  }

  if (meta && typeof meta === "object" && meta.kind === "proactive_prompt") {
    const triggerId = asNonEmptyString(meta.trigger_id) ?? "suggestion";
    const headline = asNonEmptyString(meta.headline);
    const promptText = asNonEmptyString(meta.prompt_text) ?? msg.content.trim();
    const relatedPaths = Array.isArray(meta.related_paths)
      ? meta.related_paths.filter(
          (p): p is string => typeof p === "string" && p.trim().length > 0,
        )
      : [];

    const lines: string[] = [
      `Proactive Prompt (${triggerId})${headline ? `: ${headline}` : ""}`,
    ];
    if (relatedPaths.length > 0) {
      lines.push(`Related: ${relatedPaths.map((p) => `@${p}`).join(", ")}`);
    } else if (msg.related_path) {
      lines.push(`Related: ${formatLineRef(msg.related_path)}`);
    }
    if (promptText) {
      lines.push("", promptText);
    }
    return lines.join("\n");
  }

  const lines: string[] = [
    `From: ${sender}${msg.to_agent ? ` -> @${msg.to_agent}` : ""}`,
  ];
  if (msg.related_path) {
    lines.push(`Ref: ${formatLineRef(msg.related_path)}`);
  }
  if (msg.content.trim()) {
    lines.push("", msg.content.trim());
  }
  return lines.join("\n");
}

export interface QaEntryLike {
  question: string;
  answer: string;
  responder: string;
  responder_name?: string | null;
  context?: {
    path: string;
    start_line: number;
    end_line: number;
    branch?: string | null;
  } | null;
}

export function formatQaForAgent(qa: QaEntryLike): string {
  const responder = qa.responder_name?.trim() || qa.responder;
  const lines: string[] = [
    `Question: ${qa.question.trim()}`,
    `Responder: ${responder}`,
  ];
  if (qa.context) {
    const ref = formatLineRef(
      qa.context.path,
      qa.context.start_line,
      qa.context.end_line,
    );
    const branchSuffix = qa.context.branch
      ? ` (branch: ${qa.context.branch})`
      : "";
    lines.push(`Context: ${ref}${branchSuffix}`);
  }
  lines.push("Answer:", qa.answer.trim());
  return lines.join("\n");
}

async function writeClipboardText(text: string): Promise<boolean> {
  if (
    typeof navigator !== "undefined" &&
    navigator.clipboard &&
    typeof navigator.clipboard.writeText === "function"
  ) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // Fall through to execCommand fallback.
    }
  }

  if (typeof document === "undefined" || !document.body) {
    return false;
  }

  const textarea = document.createElement("textarea");
  textarea.value = text;
  textarea.setAttribute("readonly", "");
  textarea.style.position = "fixed";
  textarea.style.top = "-9999px";
  textarea.style.left = "-9999px";
  textarea.style.opacity = "0";
  document.body.appendChild(textarea);

  let copied = false;
  try {
    textarea.focus();
    textarea.select();
    copied = document.execCommand("copy");
  } catch {
    copied = false;
  } finally {
    document.body.removeChild(textarea);
  }
  return copied;
}

export async function copyToClipboardForAgent(
  text: string,
  targetSummary: string,
): Promise<boolean> {
  const ok = await writeClipboardText(text);
  if (ok) {
    showCopyToast(targetSummary);
  }
  return ok;
}

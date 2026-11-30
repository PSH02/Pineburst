import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Bot,
  Check,
  CheckCircle2,
  FlaskConical,
  GitFork,
  KeyRound,
  Loader2,
  Plus,
  RotateCcw,
  Save,
  ShieldCheck,
  Terminal,
  Trash2,
  X,
  XCircle,
} from "lucide-react";
import {
  registerWorker,
  removeWorker,
  resetWorker,
  testWorker,
} from "../lib/api";
import { useTranslation } from "../i18n";
import type {
  WorkerConfig,
  WorkerRunnerConfig,
  WorkerTestResult,
  WorkerTier,
  WorkerView,
} from "../types/pineburst";
import {
  FRUIT_KINDS,
  FRUIT_PASTEL_COLORS,
  FruitAvatar,
  isFruitKind,
  resolveAgentFruit,
  statusToFruitExpression,
  type FruitKind,
} from "./FruitIcons";

export interface WorkerSettingsModalProps {
  open: boolean;
  workers: WorkerView[];
  initialWorkerId?: string | null;
  onClose: () => void;
}

type RunnerTab = "cli" | "openai_compatible";

interface WorkerFormState {
  id: string;
  idTouched: boolean;
  displayName: string;
  role: string;
  fruitIcon: FruitKind;
  fruitTouched: boolean;
  enabled: boolean;
  autoWorktree: boolean;
  fallbackWorkerId: string;
  tier: WorkerTier;
  verifyCmd: string;
  maxVerifyRetries: string;
  maxDiffLines: string;
  runnerType: RunnerTab;
  // CLI runner
  cliCommand: string;
  cliArgsText: string;
  cliCwd: string;
  // OpenAI Compatible runner
  oaiBaseUrl: string;
  oaiModel: string;
  oaiApiKeyEnv: string;
  oaiSystemPrompt: string;
}

const CLI_ARG_CHIPS = ["{{prompt}}", "{{file}}", "{{cwd}}"] as const;

const TIER_OPTIONS: ReadonlyArray<{
  value: WorkerTier;
  label: string;
  description: string;
}> = [
  {
    value: "heavy",
    label: "Heavy",
    description: "Complex architecture",
  },
  {
    value: "standard",
    label: "Standard",
    description: "Balanced coding & tests",
  },
  {
    value: "fast",
    label: "Fast",
    description: "Docs & quick edits",
  },
];

function parseArgsInput(raw: string): string[] {
  const result: string[] = [];
  let current = "";
  let quote: '"' | "'" | null = null;
  let inToken = false;

  for (let i = 0; i < raw.length; i += 1) {
    const ch = raw[i];
    if (quote) {
      if (ch === "\\" && i + 1 < raw.length) {
        current += raw[i + 1];
        i += 1;
      } else if (ch === quote) {
        quote = null;
      } else {
        current += ch;
      }
      inToken = true;
      continue;
    }

    if (ch === '"' || ch === "'") {
      quote = ch;
      inToken = true;
      continue;
    }

    if (ch === "," || ch === "\n" || ch === "\r" || ch === " " || ch === "\t") {
      if (inToken) {
        result.push(current);
        current = "";
        inToken = false;
      }
      continue;
    }

    current += ch;
    inToken = true;
  }

  if (inToken) {
    result.push(current);
  }
  return result;
}

function formatArgsInput(args?: string[]): string {
  if (!args || args.length === 0) return "";
  return args
    .map((arg) => {
      if (/[\s,"']/.test(arg)) {
        return `"${arg.replace(/"/g, '\\"')}"`;
      }
      return arg;
    })
    .join(" ");
}

function deriveWorkerId(
  role: string,
  displayName: string,
  existingIds: string[],
): string {
  const stopWords = new Set([
    "and",
    "the",
    "for",
    "with",
    "to",
    "of",
    "in",
    "on",
    "a",
    "an",
    "or",
  ]);
  const source = role.trim() || displayName.trim();
  const words = source
    .toLowerCase()
    .split(/[^a-z0-9]+/)
    .filter((w) => w.length > 0 && !stopWords.has(w))
    .slice(0, 3);
  const fallbackWords = displayName
    .toLowerCase()
    .split(/[^a-z0-9]+/)
    .filter((w) => w.length > 0)
    .slice(0, 3);
  const base =
    words.length > 0
      ? words.join("-")
      : fallbackWords.length > 0
        ? fallbackWords.join("-")
        : "worker";
  if (!existingIds.includes(base)) return base;
  for (let i = 2; i < 1000; i += 1) {
    const candidate = `${base}-${i}`;
    if (!existingIds.includes(candidate)) return candidate;
  }
  return base;
}

function createEmptyForm(): WorkerFormState {
  return {
    id: "",
    idTouched: false,
    displayName: "",
    role: "",
    fruitIcon: "orange",
    fruitTouched: false,
    enabled: true,
    autoWorktree: false,
    fallbackWorkerId: "",
    tier: "standard",
    verifyCmd: "",
    maxVerifyRetries: "0",
    maxDiffLines: "",
    runnerType: "cli",
    cliCommand: "",
    cliArgsText: "",
    cliCwd: "",
    oaiBaseUrl: "http://localhost:11434/v1",
    oaiModel: "",
    oaiApiKeyEnv: "",
    oaiSystemPrompt: "",
  };
}

function formFromWorker(worker: WorkerView): WorkerFormState {
  const resolvedFruit = isFruitKind(worker.fruit_icon)
    ? worker.fruit_icon
    : resolveAgentFruit(worker.id, worker.avatar);

  const cliRunner = worker.runner.type === "cli" ? worker.runner : null;
  const oaiRunner =
    worker.runner.type === "openai_compatible" ? worker.runner : null;

  return {
    id: worker.id,
    idTouched: true,
    displayName: worker.display_name,
    role: worker.role,
    fruitIcon: resolvedFruit,
    fruitTouched: true,
    enabled: worker.enabled,
    autoWorktree: worker.auto_worktree,
    fallbackWorkerId: worker.fallback_worker_id ?? "",
    tier: worker.tier ?? "standard",
    verifyCmd: worker.verify_cmd ?? "",
    maxVerifyRetries: String(worker.max_verify_retries ?? 0),
    maxDiffLines:
      worker.max_diff_lines != null ? String(worker.max_diff_lines) : "",
    runnerType: cliRunner ? "cli" : "openai_compatible",
    cliCommand: cliRunner ? cliRunner.command : "",
    cliArgsText: cliRunner ? formatArgsInput(cliRunner.args) : "",
    cliCwd: cliRunner ? (cliRunner.cwd ?? "") : "",
    oaiBaseUrl: oaiRunner ? oaiRunner.base_url : "http://localhost:11434/v1",
    oaiModel: oaiRunner ? oaiRunner.model : "",
    oaiApiKeyEnv: oaiRunner ? (oaiRunner.api_key_env ?? "") : "",
    oaiSystemPrompt: oaiRunner ? (oaiRunner.system_prompt ?? "") : "",
  };
}

function statusBadgeStyle(
  status: WorkerView["status"],
  t: ReturnType<typeof useTranslation>["t"],
): {
  label: string;
  className: string;
} {
  switch (status) {
    case "running":
      return {
        label: t("hub.statusRunning"),
        className:
          "border-[var(--pb-accent)]/30 bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]",
      };
    case "verifying":
      return {
        label: t("hub.statusVerifying"),
        className:
          "border-sky-500/35 bg-sky-500/10 text-sky-700 dark:text-sky-300",
      };
    case "exhausted":
      return {
        label: t("hub.statusExhausted"),
        className:
          "border-[var(--pb-warning)]/35 bg-[var(--pb-warning-soft)] text-[var(--pb-warning)]",
      };
    case "disabled":
      return {
        label: t("hub.statusDisabled"),
        className:
          "border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] text-[var(--pb-text-faint)]",
      };
    case "standby":
    default:
      return {
        label: t("hub.statusStandby"),
        className:
          "border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] text-[var(--pb-text-muted)]",
      };
  }
}

export function WorkerSettingsModal({
  open,
  workers,
  initialWorkerId,
  onClose,
}: WorkerSettingsModalProps) {
  const { t } = useTranslation();
  const [selectedWorkerId, setSelectedWorkerId] = useState<string | null>(
    initialWorkerId ?? null,
  );
  const [localSavedWorker, setLocalSavedWorker] = useState<WorkerView | null>(
    null,
  );
  const [form, setForm] = useState<WorkerFormState>(createEmptyForm);
  const [isDirty, setIsDirty] = useState(false);

  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [resetting, setResetting] = useState(false);

  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [savedNotice, setSavedNotice] = useState<string | null>(null);
  const [testResult, setTestResult] = useState<WorkerTestResult | null>(null);

  const loadTarget = useCallback(
    (targetId: string | null) => {
      setSelectedWorkerId(targetId);
      setLocalSavedWorker(null);
      setErrorMessage(null);
      setSavedNotice(null);
      setTestResult(null);
      setIsDirty(false);

      if (targetId) {
        const found = workers.find((w) => w.id === targetId);
        if (found) {
          setForm(formFromWorker(found));
          return;
        }
      }
      setForm(createEmptyForm());
    },
    [workers],
  );

  // Sync modal state whenever it opens or initialWorkerId changes
  useEffect(() => {
    if (!open) return;
    loadTarget(initialWorkerId ?? null);
    // Intentionally reset only on open / initialWorkerId transitions, not on live worker updates
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, initialWorkerId]);

  // Escape key closes cleanly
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

  const editingWorker = useMemo(() => {
    if (!selectedWorkerId) return null;
    return (
      workers.find((w) => w.id === selectedWorkerId) ??
      (localSavedWorker && localSavedWorker.id === selectedWorkerId
        ? localSavedWorker
        : null)
    );
  }, [selectedWorkerId, workers, localSavedWorker]);
  const isEditing = editingWorker !== null;

  const parsedArgs = useMemo(
    () => parseArgsInput(form.cliArgsText),
    [form.cliArgsText],
  );

  const fallbackCandidates = useMemo(
    () => workers.filter((w) => w.id !== (isEditing ? editingWorker.id : form.id.trim())),
    [workers, isEditing, editingWorker, form.id],
  );

  const updateForm = <K extends keyof WorkerFormState>(
    key: K,
    value: WorkerFormState[K],
  ) => {
    const existingIds = workers.map((w) => w.id);
    setForm((prev) => {
      const next = { ...prev, [key]: value };
      if (key === "id") {
        next.idTouched = String(value).trim().length > 0;
      }
      if (
        !isEditing &&
        !prev.idTouched &&
        (key === "role" || key === "displayName")
      ) {
        const nextRole = key === "role" ? String(value) : prev.role;
        const nextName =
          key === "displayName" ? String(value) : prev.displayName;
        if (nextRole.trim() || nextName.trim()) {
          next.id = deriveWorkerId(nextRole, nextName, existingIds);
        } else {
          next.id = "";
        }
      }
      if (!isEditing && !prev.fruitTouched && next.id.trim()) {
        next.fruitIcon = resolveAgentFruit(next.id.trim());
      }
      return next;
    });
    setIsDirty(true);
    setSavedNotice(null);
    setErrorMessage(null);
  };

  const handleAppendArgChip = (chip: string) => {
    const existing = form.cliArgsText.trimEnd();
    const nextText = existing.length > 0 ? `${existing} ${chip}` : chip;
    updateForm("cliArgsText", nextText);
  };

  const validateAndBuildConfig = (): WorkerConfig | null => {
    const trimmedId = (isEditing ? editingWorker.id : form.id).trim();
    if (!trimmedId) {
      setErrorMessage("Worker ID is required (e.g. sonnet-tester).");
      return null;
    }
    if (!/^[a-zA-Z0-9._-]+$/.test(trimmedId)) {
      setErrorMessage(
        "Worker ID may only contain letters, numbers, '.', '_' or '-'.",
      );
      return null;
    }
    if (!isEditing && workers.some((w) => w.id === trimmedId)) {
      setErrorMessage(
        `Worker "${trimmedId}" already exists. Select it from the top bar to edit.`,
      );
      return null;
    }

    const displayName = form.displayName.trim() || trimmedId;
    const role = form.role.trim() || "Worker";

    let runner: WorkerRunnerConfig;
    if (form.runnerType === "cli") {
      const command = form.cliCommand.trim();
      if (!command) {
        setErrorMessage("CLI Command is required (e.g. claude, codex, opencode).");
        return null;
      }
      const cwdTrimmed = form.cliCwd.trim();
      runner = {
        type: "cli",
        command,
        args: parsedArgs,
        cwd: cwdTrimmed ? cwdTrimmed : null,
      };
    } else {
      const baseUrl = form.oaiBaseUrl.trim();
      const model = form.oaiModel.trim();
      if (!baseUrl) {
        setErrorMessage(
          "Base URL is required (e.g. http://localhost:11434/v1).",
        );
        return null;
      }
      if (!model) {
        setErrorMessage("Model is required (e.g. qwen2.5-coder).");
        return null;
      }
      const envTrimmed = form.oaiApiKeyEnv.trim();
      const promptTrimmed = form.oaiSystemPrompt.trim();
      runner = {
        type: "openai_compatible",
        base_url: baseUrl,
        model,
        api_key_env: envTrimmed ? envTrimmed : null,
        system_prompt: promptTrimmed ? promptTrimmed : null,
      };
    }

    const retriesRaw = form.maxVerifyRetries.trim();
    const parsedMaxVerifyRetries = retriesRaw === "" ? 0 : Number(retriesRaw);
    if (
      !Number.isInteger(parsedMaxVerifyRetries) ||
      parsedMaxVerifyRetries < 0 ||
      parsedMaxVerifyRetries > 5
    ) {
      setErrorMessage(
        "Max Verify Retries must be a whole number between 0 and 5.",
      );
      return null;
    }

    const maxDiffRaw = form.maxDiffLines.trim();
    let parsedMaxDiffLines: number | null = null;
    if (maxDiffRaw !== "") {
      const n = Number(maxDiffRaw);
      if (!Number.isInteger(n) || n <= 0) {
        setErrorMessage(
          "Max Diff Lines must be a positive whole number (e.g. 200).",
        );
        return null;
      }
      parsedMaxDiffLines = n;
    }

    const fallback = form.fallbackWorkerId.trim();
    const verifyCmdTrimmed = form.verifyCmd.trim();
    return {
      id: trimmedId,
      display_name: displayName,
      role,
      fruit_icon: form.fruitIcon,
      enabled: form.enabled,
      auto_worktree: form.autoWorktree,
      fallback_worker_id: fallback && fallback !== trimmedId ? fallback : null,
      tier: form.tier,
      verify_cmd: verifyCmdTrimmed ? verifyCmdTrimmed : null,
      max_verify_retries: parsedMaxVerifyRetries,
      max_diff_lines: parsedMaxDiffLines,
      runner,
    };
  };

  const handleSave = async (): Promise<WorkerView | null> => {
    const config = validateAndBuildConfig();
    if (!config) return null;

    setSaving(true);
    setErrorMessage(null);
    setSavedNotice(null);
    try {
      const saved = await registerWorker(config);
      setLocalSavedWorker(saved);
      setSelectedWorkerId(saved.id);
      setForm(formFromWorker(saved));
      setIsDirty(false);
      setSavedNotice(`Saved "${saved.display_name}" to .pineburst.json`);
      return saved;
    } catch (err: unknown) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
      return null;
    } finally {
      setSaving(false);
    }
  };

  const handleTest = async () => {
    setErrorMessage(null);
    setTestResult(null);

    let targetId = isEditing ? editingWorker.id : null;
    if (!targetId || isDirty) {
      const saved = await handleSave();
      if (!saved) return;
      targetId = saved.id;
    }

    setTesting(true);
    try {
      const res = await testWorker(targetId);
      setTestResult(res);
    } catch (err: unknown) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setTesting(false);
    }
  };

  const handleDelete = async () => {
    if (!editingWorker) return;
    setDeleting(true);
    setErrorMessage(null);
    try {
      await removeWorker(editingWorker.id);
      onClose();
    } catch (err: unknown) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
      setDeleting(false);
    }
  };

  const handleReset = async () => {
    if (!editingWorker) return;
    setResetting(true);
    setErrorMessage(null);
    setSavedNotice(null);
    try {
      const updated = await resetWorker(editingWorker.id);
      setLocalSavedWorker(updated);
      setSavedNotice(
        `Worker "${updated.display_name}" reset to ${updated.status}.`,
      );
    } catch (err: unknown) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setResetting(false);
    }
  };

  if (!open) return null;

  const busy = saving || testing || deleting || resetting;
  const activeBadge = editingWorker
    ? statusBadgeStyle(editingWorker.status, t)
    : null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-4 backdrop-blur-xs dark:bg-black/70"
      onClick={(e) => {
        if (e.target === e.currentTarget) {
          onClose();
        }
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="worker-settings-modal-title"
        className="flex max-h-[88vh] w-full max-w-2xl flex-col overflow-hidden rounded-2xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] shadow-[var(--pb-shadow-lg)]"
      >
        {/* Header */}
        <div className="flex items-center justify-between border-b border-[var(--pb-border)] px-4 py-3">
          <div className="flex min-w-0 items-center gap-2.5">
            <div className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border border-[var(--pb-border)] bg-[var(--pb-surface)]">
              <FruitAvatar
                fruit={form.fruitIcon}
                size={18}
                expression={
                  editingWorker
                    ? statusToFruitExpression(editingWorker.status)
                    : "neutral"
                }
              />
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <h2
                  id="worker-settings-modal-title"
                  className="truncate text-sm font-semibold tracking-tight text-[var(--pb-text)]"
                >
                  {isEditing
                    ? `${t("hub.editWorker")} · ${editingWorker.display_name}`
                    : t("hub.addWorker")}
                </h2>
                {isEditing && activeBadge ? (
                  <span
                    className={`inline-flex items-center rounded-full border px-2 py-0.5 text-[10px] font-medium ${activeBadge.className}`}
                  >
                    {activeBadge.label}
                  </span>
                ) : (
                  <span className="inline-flex items-center rounded-full border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-2 py-0.5 text-[10px] font-medium text-[var(--pb-text-muted)]">
                    {t("hub.addWorker")}
                  </span>
                )}
              </div>
              <p className="mt-0.5 truncate text-[11px] text-[var(--pb-text-faint)]">
                <code className="font-mono text-[10.5px] text-[var(--pb-text-muted)]">
                  .pineburst.json
                </code>{" "}
                · worker_pool
                {isEditing && editingWorker.total_runs > 0
                  ? ` · ${editingWorker.total_runs} run${editingWorker.total_runs === 1 ? "" : "s"}`
                  : ""}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1 text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
            aria-label={t("common.close")}
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Top Worker Pill Selector */}
        <div className="flex items-center gap-1.5 overflow-x-auto border-b border-[var(--pb-border)] bg-[var(--pb-surface)] px-4 py-2">
          <button
            type="button"
            onClick={() => loadTarget(null)}
            disabled={busy}
            className={`inline-flex shrink-0 items-center gap-1.5 rounded-lg border px-2.5 py-1 text-[11px] font-medium transition-all active:scale-95 ${
              !isEditing
                ? "border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                : "border-transparent text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
            }`}
          >
            <Plus className="h-3 w-3" />
            <span>{t("hub.addWorker")}</span>
          </button>

          {workers.map((w) => {
            const active = selectedWorkerId === w.id;
            const fruit = isFruitKind(w.fruit_icon)
              ? w.fruit_icon
              : resolveAgentFruit(w.id, w.avatar);
            return (
              <button
                key={w.id}
                type="button"
                onClick={() => loadTarget(w.id)}
                disabled={busy}
                className={`inline-flex shrink-0 items-center gap-1.5 rounded-lg border px-2.5 py-1 text-[11px] font-medium transition-all active:scale-95 ${
                  active
                    ? "border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                    : "border-transparent text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                }`}
              >
                <FruitAvatar
                  fruit={fruit}
                  agentId={w.id}
                  size={14}
                  expression={statusToFruitExpression(w.status)}
                />
                <span className="max-w-[120px] truncate">{w.display_name}</span>
                {w.status === "verifying" && (
                  <span
                    className="h-1.5 w-1.5 rounded-full bg-sky-500"
                    title={t("hub.statusVerifying")}
                  />
                )}
                {w.status === "exhausted" && (
                  <span
                    className="h-1.5 w-1.5 rounded-full bg-[var(--pb-warning)]"
                    title={t("hub.statusExhausted")}
                  />
                )}
                {!w.enabled && (
                  <span
                    className="h-1.5 w-1.5 rounded-full bg-[var(--pb-text-faint)]"
                    title={t("hub.statusDisabled")}
                  />
                )}
              </button>
            );
          })}
        </div>

        {/* Scrollable Body */}
        <div className="flex-1 space-y-4 overflow-y-auto p-4">
          {/* Existing worker last error banner */}
          {isEditing && editingWorker.last_error && (
            <div className="flex items-start gap-2 rounded-xl border border-[var(--pb-warning)]/30 bg-[var(--pb-warning-soft)] px-3 py-2 text-[11px] text-[var(--pb-warning)]">
              <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
              <div className="min-w-0 flex-1">
                <span className="font-semibold">{t("common.error")}: </span>
                <span className="break-words text-[var(--pb-text)]">
                  {editingWorker.last_error}
                </span>
              </div>
            </div>
          )}

          {/* Basic Identity Section */}
          <section className="space-y-3 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-3.5">
            <div className="flex items-center justify-between">
              <h3 className="text-xs font-semibold text-[var(--pb-text)]">
                {t("settings.workerSettings")}
              </h3>
              {isEditing && (
                <span className="font-mono text-[10px] text-[var(--pb-text-faint)]">
                  {editingWorker.id}
                </span>
              )}
            </div>

            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <label className="block space-y-1">
                <span className="flex items-center justify-between text-[11px] font-medium text-[var(--pb-text-muted)]">
                  <span>Worker ID</span>
                  {isEditing && (
                    <span className="text-[10px] text-[var(--pb-text-faint)]">
                      {t("code.readOnly")}
                    </span>
                  )}
                </span>
                <input
                  type="text"
                  value={form.id}
                  onChange={(e) => updateForm("id", e.target.value)}
                  disabled={isEditing || busy}
                  placeholder="sonnet-tester"
                  className="w-full rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2.5 py-1.5 font-mono text-xs text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-accent)] focus:outline-none disabled:cursor-not-allowed disabled:bg-[var(--pb-subtle)] disabled:text-[var(--pb-text-muted)]"
                />
              </label>

              <label className="block space-y-1">
                <span className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                  Display Name
                </span>
                <input
                  type="text"
                  value={form.displayName}
                  onChange={(e) => updateForm("displayName", e.target.value)}
                  disabled={busy}
                  placeholder="Claude Sonnet"
                  className="w-full rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2.5 py-1.5 text-xs text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-accent)] focus:outline-none"
                />
              </label>
            </div>

            <label className="block space-y-1">
              <span className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                Role
              </span>
              <input
                type="text"
                value={form.role}
                onChange={(e) => updateForm("role", e.target.value)}
                disabled={busy}
                placeholder="Write unit tests and verify"
                className="w-full rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2.5 py-1.5 text-xs text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-accent)] focus:outline-none"
              />
            </label>

            {/* Fruit Avatar Picker */}
            <div className="space-y-1.5">
              <span className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                Fruit Avatar
              </span>
              <div className="flex flex-wrap items-center gap-2">
                {FRUIT_KINDS.map((fruit) => {
                  const active = form.fruitIcon === fruit;
                  const pastel = FRUIT_PASTEL_COLORS[fruit];
                  return (
                    <button
                      key={fruit}
                      type="button"
                      disabled={busy}
                      onClick={() => {
                        setForm((prev) => ({
                          ...prev,
                          fruitIcon: fruit,
                          fruitTouched: true,
                        }));
                        setIsDirty(true);
                        setSavedNotice(null);
                      }}
                      title={fruit}
                      aria-label={`Select ${fruit} avatar`}
                      aria-pressed={active}
                      style={
                        active
                          ? {
                              borderColor: pastel,
                              boxShadow: `0 0 0 2px ${pastel}40`,
                              backgroundColor: `${pastel}18`,
                            }
                          : undefined
                      }
                      className={`flex h-8 w-8 items-center justify-center rounded-lg border transition-all active:scale-95 ${
                        active
                          ? ""
                          : "border-[var(--pb-border)] bg-[var(--pb-elevated)] hover:border-[var(--pb-border-strong)] hover:bg-[var(--pb-hover)]"
                      }`}
                    >
                      <FruitAvatar fruit={fruit} size={18} />
                    </button>
                  );
                })}
              </div>
            </div>

            {/* Toggles & Fallback Worker */}
            <div className="grid grid-cols-1 gap-2.5 pt-1 sm:grid-cols-2">
              <label className="flex cursor-pointer items-center justify-between gap-3 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-elevated)] px-3 py-2">
                <div className="min-w-0">
                  <div className="text-xs font-medium text-[var(--pb-text)]">
                    {t("common.enabled")}
                  </div>
                  <div className="text-[10.5px] text-[var(--pb-text-faint)]">
                    Allow agents to dispatch tasks
                  </div>
                </div>
                <input
                  type="checkbox"
                  checked={form.enabled}
                  onChange={(e) => updateForm("enabled", e.target.checked)}
                  disabled={busy}
                  className="h-4 w-4 accent-[var(--pb-accent)]"
                />
              </label>

              <label className="flex cursor-pointer items-center justify-between gap-3 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-elevated)] px-3 py-2">
                <div className="min-w-0">
                  <div className="flex items-center gap-1 text-xs font-medium text-[var(--pb-text)]">
                    <GitFork className="h-3 w-3 text-[var(--pb-text-muted)]" />
                    <span>{t("hub.worktreeBadge")}</span>
                  </div>
                  <div className="truncate font-mono text-[10px] text-[var(--pb-text-faint)]">
                    .pineburst-worktrees/&lt;id&gt;
                  </div>
                </div>
                <input
                  type="checkbox"
                  checked={form.autoWorktree}
                  onChange={(e) => updateForm("autoWorktree", e.target.checked)}
                  disabled={busy}
                  className="h-4 w-4 accent-[var(--pb-accent)]"
                />
              </label>
            </div>

            <label className="block space-y-1">
              <span className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                {t("workerModal.autoFallbackLabel")}
              </span>
              <select
                value={form.fallbackWorkerId}
                onChange={(e) => updateForm("fallbackWorkerId", e.target.value)}
                disabled={busy}
                className="w-full rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2.5 py-1.5 text-xs text-[var(--pb-text)] focus:border-[var(--pb-accent)] focus:outline-none"
              >
                <option value="">None (notify hub board only)</option>
                {fallbackCandidates.map((w) => (
                  <option key={w.id} value={w.id}>
                    {w.display_name} ({w.id})
                  </option>
                ))}
              </select>
            </label>
          </section>

          {/* Tier & Verification Gate Section */}
          <section className="space-y-3 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-3.5">
            <div className="flex items-center justify-between gap-2">
              <h3 className="flex items-center gap-1.5 text-xs font-semibold text-[var(--pb-text)]">
                <ShieldCheck className="h-3.5 w-3.5 text-[var(--pb-accent)]" />
                <span>{t("workerModal.tierAndVerification")}</span>
              </h3>
              <span className="rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--pb-text-muted)]">
                {t("workerModal.verificationGateBadge")}
              </span>
            </div>

            {/* 3-Way Segmented Tier Selector */}
            <div className="space-y-1.5">
              <span className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                Worker Tier
              </span>
              <div
                role="radiogroup"
                aria-label="Worker tier"
                className="grid grid-cols-3 gap-1 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-1"
              >
                {TIER_OPTIONS.map((option) => {
                  const active = form.tier === option.value;
                  const localizedTierLabel =
                    option.value === "heavy"
                      ? t("hub.tierHeavy")
                      : option.value === "fast"
                        ? t("hub.tierFast")
                        : t("hub.tierStandard");
                  return (
                    <button
                      key={option.value}
                      type="button"
                      role="radio"
                      aria-checked={active}
                      disabled={busy}
                      onClick={() => updateForm("tier", option.value)}
                      className={`rounded-lg border px-2.5 py-1.5 text-left transition-all active:scale-95 ${
                        active
                          ? "border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                          : "border-transparent text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
                      }`}
                    >
                      <div className="text-xs font-semibold leading-tight">
                        {localizedTierLabel}
                      </div>
                      <div className="mt-0.5 truncate text-[10px] leading-tight text-[var(--pb-text-faint)]">
                        {option.description}
                      </div>
                    </button>
                  );
                })}
              </div>
            </div>

            <label className="block space-y-1">
              <span className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                {t("hub.defaultVerifyCmd")}
              </span>
              <input
                type="text"
                value={form.verifyCmd}
                onChange={(e) => updateForm("verifyCmd", e.target.value)}
                disabled={busy}
                placeholder="cargo test --quiet or pnpm tsc --noEmit"
                className="w-full rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2.5 py-1.5 font-mono text-xs text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-accent)] focus:outline-none"
              />
              <p className="text-[10.5px] text-[var(--pb-text-faint)]">
                Falls back to{" "}
                <code className="font-mono text-[10px] text-[var(--pb-text-muted)]">
                  worker_pool.default_verify_cmd
                </code>{" "}
                if blank.
              </p>
            </label>

            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <label className="block space-y-1">
                <span className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                  Max Verify Retries (0–5)
                </span>
                <input
                  type="number"
                  min={0}
                  max={5}
                  step={1}
                  value={form.maxVerifyRetries}
                  onChange={(e) =>
                    updateForm("maxVerifyRetries", e.target.value)
                  }
                  disabled={busy}
                  placeholder="0"
                  className="w-full rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2.5 py-1.5 font-mono text-xs tabular-nums text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-accent)] focus:outline-none"
                />
                <p className="text-[10.5px] text-[var(--pb-text-faint)]">
                  Self-correction retries on verify failure.
                </p>
              </label>

              <label className="block space-y-1">
                <span className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                  Max Diff Lines (optional)
                </span>
                <input
                  type="number"
                  min={1}
                  step={1}
                  value={form.maxDiffLines}
                  onChange={(e) => updateForm("maxDiffLines", e.target.value)}
                  disabled={busy}
                  placeholder="200"
                  className="w-full rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2.5 py-1.5 font-mono text-xs tabular-nums text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-accent)] focus:outline-none"
                />
                <p className="text-[10.5px] text-[var(--pb-text-faint)]">
                  {t("workerModal.blastRadiusHint")}
                </p>
              </label>
            </div>
          </section>

          {/* Runner Configuration Section */}
          <section className="space-y-3 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-3.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h3 className="text-xs font-semibold text-[var(--pb-text)]">
                Runner Configuration
              </h3>

              {/* Segmented Runner Type Tabs */}
              <div
                className="inline-flex items-center rounded-xl border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-0.5"
                role="tablist"
                aria-label="Worker runner type"
              >
                <button
                  type="button"
                  role="tab"
                  aria-selected={form.runnerType === "cli"}
                  disabled={busy}
                  onClick={() => updateForm("runnerType", "cli")}
                  className={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium transition-all active:scale-95 ${
                    form.runnerType === "cli"
                      ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                      : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
                  }`}
                >
                  <Terminal className="h-3.5 w-3.5" />
                  <span>CLI</span>
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={form.runnerType === "openai_compatible"}
                  disabled={busy}
                  onClick={() => updateForm("runnerType", "openai_compatible")}
                  className={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium transition-all active:scale-95 ${
                    form.runnerType === "openai_compatible"
                      ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                      : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
                  }`}
                >
                  <Bot className="h-3.5 w-3.5" />
                  <span>OpenAI Compatible</span>
                </button>
              </div>
            </div>

            {form.runnerType === "cli" ? (
              <div className="space-y-3">
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <label className="block space-y-1">
                    <span className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                      Command
                    </span>
                    <input
                      type="text"
                      value={form.cliCommand}
                      onChange={(e) => updateForm("cliCommand", e.target.value)}
                      disabled={busy}
                      placeholder="claude"
                      className="w-full rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2.5 py-1.5 font-mono text-xs text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-accent)] focus:outline-none"
                    />
                  </label>

                  <label className="block space-y-1">
                    <span className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                      Working Directory (optional)
                    </span>
                    <input
                      type="text"
                      value={form.cliCwd}
                      onChange={(e) => updateForm("cliCwd", e.target.value)}
                      disabled={busy}
                      placeholder="Workspace root (default)"
                      className="w-full rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2.5 py-1.5 font-mono text-xs text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-accent)] focus:outline-none"
                    />
                  </label>
                </div>

                <div className="space-y-1.5">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <label
                      htmlFor="worker-cli-args"
                      className="text-[11px] font-medium text-[var(--pb-text-muted)]"
                    >
                      Args (space, comma, or newline separated)
                    </label>
                    <div className="flex items-center gap-1">
                      <span className="text-[10px] text-[var(--pb-text-faint)]">
                        Insert:
                      </span>
                      {CLI_ARG_CHIPS.map((chip) => (
                        <button
                          key={chip}
                          type="button"
                          disabled={busy}
                          onClick={() => handleAppendArgChip(chip)}
                          className="rounded-md border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
                        >
                          {chip}
                        </button>
                      ))}
                    </div>
                  </div>
                  <textarea
                    id="worker-cli-args"
                    rows={2}
                    value={form.cliArgsText}
                    onChange={(e) => updateForm("cliArgsText", e.target.value)}
                    disabled={busy}
                    placeholder="-p {{prompt}} --output-format text"
                    className="w-full resize-y rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2.5 py-1.5 font-mono text-xs text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-accent)] focus:outline-none"
                  />
                  {parsedArgs.length > 0 && (
                    <div className="flex flex-wrap items-center gap-1 pt-0.5">
                      <span className="text-[10px] text-[var(--pb-text-faint)]">
                        Tokens:
                      </span>
                      {parsedArgs.map((arg, idx) => (
                        <span
                          key={`${arg}-${idx}`}
                          className="rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10.5px] text-[var(--pb-text)]"
                        >
                          {arg}
                        </span>
                      ))}
                    </div>
                  )}
                </div>
              </div>
            ) : (
              <div className="space-y-3">
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <label className="block space-y-1">
                    <span className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                      Base URL
                    </span>
                    <input
                      type="text"
                      value={form.oaiBaseUrl}
                      onChange={(e) => updateForm("oaiBaseUrl", e.target.value)}
                      disabled={busy}
                      placeholder="http://localhost:11434/v1"
                      className="w-full rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2.5 py-1.5 font-mono text-xs text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-accent)] focus:outline-none"
                    />
                  </label>

                  <label className="block space-y-1">
                    <span className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                      Model
                    </span>
                    <input
                      type="text"
                      value={form.oaiModel}
                      onChange={(e) => updateForm("oaiModel", e.target.value)}
                      disabled={busy}
                      placeholder="qwen2.5-coder"
                      className="w-full rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2.5 py-1.5 font-mono text-xs text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-accent)] focus:outline-none"
                    />
                  </label>
                </div>

                <label className="block space-y-1">
                  <span className="flex items-center gap-1 text-[11px] font-medium text-[var(--pb-text-muted)]">
                    <KeyRound className="h-3 w-3" />
                    <span>API Key Env Var</span>
                  </span>
                  <input
                    type="text"
                    value={form.oaiApiKeyEnv}
                    onChange={(e) => updateForm("oaiApiKeyEnv", e.target.value)}
                    disabled={busy}
                    placeholder="LOCAL_LLM_API_KEY"
                    className="w-full rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2.5 py-1.5 font-mono text-xs text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-accent)] focus:outline-none"
                  />
                  <p className="text-[10.5px] text-[var(--pb-text-faint)]">
                    Pineburst stores only the environment variable{" "}
                    <strong className="font-medium text-[var(--pb-text-muted)]">
                      name
                    </strong>{" "}
                    (e.g.{" "}
                    <code className="font-mono text-[10px]">
                      OPENAI_API_KEY
                    </code>
                    ), never the plaintext API key.
                  </p>
                </label>

                <label className="block space-y-1">
                  <span className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                    System Prompt (optional)
                  </span>
                  <textarea
                    rows={3}
                    value={form.oaiSystemPrompt}
                    onChange={(e) =>
                      updateForm("oaiSystemPrompt", e.target.value)
                    }
                    disabled={busy}
                    placeholder="You are a focused coding sub-worker. Keep responses concise and accurate."
                    className="w-full resize-y rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2.5 py-1.5 text-xs text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-accent)] focus:outline-none"
                  />
                </label>
              </div>
            )}
          </section>

          {/* Feedback Banners */}
          {errorMessage && (
            <div className="flex items-start gap-2 rounded-lg border border-[var(--pb-danger)]/35 bg-[var(--pb-danger-soft)] px-3 py-2 text-xs text-[var(--pb-danger)]">
              <XCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
              <span className="break-words">{errorMessage}</span>
            </div>
          )}

          {savedNotice && (
            <div className="flex items-center gap-2 rounded-lg border border-[var(--pb-accent)]/35 bg-[var(--pb-accent-soft)] px-3 py-2 text-xs text-[var(--pb-accent)]">
              <Check className="h-3.5 w-3.5 shrink-0" />
              <span>{savedNotice}</span>
            </div>
          )}

          {testResult && (
            <div
              className={`flex items-start gap-2 rounded-lg border px-3 py-2 text-xs ${
                testResult.ok
                  ? "border-[var(--pb-accent)]/35 bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]"
                  : "border-[var(--pb-danger)]/35 bg-[var(--pb-danger-soft)] text-[var(--pb-danger)]"
              }`}
            >
              {testResult.ok ? (
                <CheckCircle2 className="mt-0.5 h-3.5 w-3.5 shrink-0" />
              ) : (
                <XCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
              )}
              <div className="min-w-0 flex-1 space-y-0.5">
                <div className="flex flex-wrap items-center gap-2 font-semibold">
                  <span>{testResult.ok ? "Connection OK" : "Test Failed"}</span>
                  {testResult.latency_ms != null && (
                    <span className="rounded border border-current/25 px-1.5 py-0.5 font-mono text-[10px] tabular-nums">
                      {testResult.latency_ms}ms
                    </span>
                  )}
                  {testResult.http_status != null && (
                    <span className="rounded border border-current/25 px-1.5 py-0.5 font-mono text-[10px] tabular-nums">
                      HTTP {testResult.http_status}
                    </span>
                  )}
                </div>
                <p className="break-words text-[11px] text-[var(--pb-text)]">
                  {testResult.message}
                </p>
              </div>
            </div>
          )}
        </div>

        {/* Footer Actions */}
        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--pb-border)] bg-[var(--pb-surface)] px-4 py-3">
          <div className="flex items-center gap-2">
            {isEditing && (
              <button
                type="button"
                onClick={() => void handleDelete()}
                disabled={busy}
                className="inline-flex items-center gap-1.5 rounded-xl border border-[var(--pb-danger)]/30 bg-[var(--pb-danger-soft)] px-2.5 py-1.5 text-xs font-medium text-[var(--pb-danger)] transition-all hover:bg-[var(--pb-danger)]/20 active:scale-95 disabled:opacity-50"
              >
                {deleting ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Trash2 className="h-3.5 w-3.5" />
                )}
                <span>{t("common.delete")}</span>
              </button>
            )}

            {isEditing && editingWorker.status === "exhausted" && (
              <button
                type="button"
                onClick={() => void handleReset()}
                disabled={busy}
                className="inline-flex items-center gap-1.5 rounded-xl border border-[var(--pb-warning)]/35 bg-[var(--pb-warning-soft)] px-2.5 py-1.5 text-xs font-medium text-[var(--pb-warning)] transition-all hover:bg-[var(--pb-warning)]/20 active:scale-95 disabled:opacity-50"
              >
                {resetting ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <RotateCcw className="h-3.5 w-3.5" />
                )}
                <span>{t("common.reset")}</span>
              </button>
            )}
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              disabled={busy}
              className="rounded-xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-3 py-1.5 text-xs font-medium text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95 disabled:opacity-50"
            >
              {t("common.close")}
            </button>

            <button
              type="button"
              onClick={() => void handleTest()}
              disabled={busy}
              className="inline-flex items-center gap-1.5 rounded-xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-3 py-1.5 text-xs font-medium text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)] transition-all hover:bg-[var(--pb-hover)] active:scale-95 disabled:opacity-50"
            >
              {testing ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <FlaskConical className="h-3.5 w-3.5" />
              )}
              <span>{t("hub.testConnection")}</span>
            </button>

            <button
              type="button"
              onClick={() => void handleSave()}
              disabled={busy}
              className="inline-flex items-center gap-1.5 rounded-xl bg-[var(--pb-primary-bg)] px-3.5 py-1.5 text-xs font-medium text-[var(--pb-primary-text)] shadow-[var(--pb-shadow-sm)] transition-all hover:bg-[var(--pb-primary-hover)] active:scale-95 disabled:opacity-50"
            >
              {saving ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Save className="h-3.5 w-3.5" />
              )}
              <span>{t("common.save")}</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

export default WorkerSettingsModal;

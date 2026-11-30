import { Fragment, useEffect, useMemo, useState } from "react";
import {
  Bookmark,
  Check,
  ChevronLeft,
  ChevronRight,
  Globe,
  Layers,
  Pin,
  Play,
  ShieldAlert,
  ShieldCheck,
  SlidersHorizontal,
  Trash2,
  User,
} from "lucide-react";
import { useTranslation } from "../i18n";
import { saveBurstPreset } from "../lib/api";
import type {
  AgentSession,
  BurstComponent,
  BurstWidget,
  RaceSession,
  RunCommandRequest,
  SpeculativeItem,
  TasteRule,
  WorkerJob,
  WorkerView,
} from "../types/pineburst";
import { McpAppSandbox } from "./McpAppSandbox";
import {
  LatestDecisionHighlight,
  RaceScorecardSection,
  SpeculativeInboxSection,
  TasteCompilerSection,
} from "./SeatbeltPanels";
import {
  FruitAvatar,
  PineappleMascot,
  statusToFruitExpression,
} from "./FruitIcons";

export interface BurstPanelProps {
  widgets: BurstWidget[];
  collapsed: boolean;
  onToggleCollapse: () => void;
  onRunCommand: (req: RunCommandRequest) => void;
  onClearWidget: (widgetId: string) => void;
  onOpenPresets: () => void;
  selectedAgentId?: string | null;
  agents?: AgentSession[];
  workers?: WorkerView[];
  workerJobs?: WorkerJob[];
  races?: RaceSession[];
  tasteRules?: TasteRule[];
  speculativeInbox?: SpeculativeItem[];
  onInspectFile?: (path: string, worktreePath?: string | null) => void;
  theme?: "dark" | "light";
}

type WidgetFormState = Record<string, string | boolean>;

function buildDefaultFormState(
  components: BurstComponent[],
  prev?: WidgetFormState,
): WidgetFormState {
  const next: WidgetFormState = {};
  for (const comp of components) {
    if (comp.type === "input") {
      next[comp.id] =
        prev && comp.id in prev ? prev[comp.id] : (comp.default_value ?? "");
    } else if (comp.type === "checkbox") {
      next[comp.id] =
        prev && comp.id in prev
          ? prev[comp.id]
          : Boolean(comp.default_value);
    } else if (comp.type === "select") {
      next[comp.id] =
        prev && comp.id in prev
          ? prev[comp.id]
          : (comp.default_value ?? comp.options[0] ?? "");
    }
  }
  return next;
}

function renderInlineMarkdown(text: string) {
  const parts = text.split(/(`[^`]+`|\*\*[^*]+\*\*)/g);
  return parts.map((part, idx) => {
    if (part.startsWith("`") && part.endsWith("`") && part.length >= 2) {
      return (
        <code
          key={idx}
          className="rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1 py-0.5 font-mono text-[11px] text-[var(--pb-text)]"
        >
          {part.slice(1, -1)}
        </code>
      );
    }
    if (part.startsWith("**") && part.endsWith("**") && part.length >= 4) {
      return (
        <strong key={idx} className="font-semibold text-[var(--pb-text)]">
          {part.slice(2, -2)}
        </strong>
      );
    }
    return <Fragment key={idx}>{part}</Fragment>;
  });
}

function getButtonVariantClass(
  variant?: string | null,
  destructive?: boolean,
): string {
  const normalized = variant?.toLowerCase();
  if (normalized === "danger" || (!normalized && destructive)) {
    return "border border-[var(--pb-danger)]/35 bg-[var(--pb-danger-soft)] text-[var(--pb-danger)] hover:border-transparent hover:bg-[var(--pb-danger-bg)] hover:text-white";
  }
  if (normalized === "secondary") {
    return "border border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] text-[var(--pb-text)] hover:bg-[var(--pb-hover)]";
  }
  return "border border-transparent bg-[var(--pb-primary-bg)] text-[var(--pb-primary-text)] shadow-[var(--pb-shadow-sm)] hover:bg-[var(--pb-primary-hover)]";
}

function getTextVariantClass(variant?: string | null): string {
  switch (variant?.toLowerCase()) {
    case "info":
      return "border-sky-500/25 bg-sky-500/10 text-sky-700 dark:text-sky-200";
    case "warning":
      return "border-[var(--pb-warning)]/30 bg-[var(--pb-warning-soft)] text-amber-800 dark:text-amber-200";
    case "error":
      return "border-[var(--pb-danger)]/30 bg-[var(--pb-danger-soft)] text-[var(--pb-danger)]";
    case "muted":
    default:
      return "border-[var(--pb-border)] bg-[var(--pb-subtle)] text-[var(--pb-text-muted)]";
  }
}

function getBadgeVariantClass(variant?: string | null): string {
  switch (variant?.toLowerCase()) {
    case "success":
    case "emerald":
      return "border-[var(--pb-accent)]/30 bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]";
    case "info":
    case "blue":
      return "border-sky-500/30 bg-sky-500/10 text-sky-700 dark:text-sky-300";
    case "warning":
    case "amber":
      return "border-[var(--pb-warning)]/30 bg-[var(--pb-warning-soft)] text-amber-700 dark:text-amber-300";
    case "error":
    case "danger":
    case "rose":
      return "border-[var(--pb-danger)]/30 bg-[var(--pb-danger-soft)] text-[var(--pb-danger)]";
    default:
      return "border-[var(--pb-border)] bg-[var(--pb-subtle)] text-[var(--pb-text-muted)]";
  }
}

interface WidgetCardProps {
  widget: BurstWidget;
  formState: WidgetFormState;
  agentColor?: string;
  agentAvatar?: string | null;
  agentStatus?: string | null;
  theme: "dark" | "light";
  onUpdateField: (fieldId: string, value: string | boolean) => void;
  onRunCommand: (req: RunCommandRequest) => void;
  onClearWidget: (widgetId: string) => void;
}

function WidgetCard({
  widget,
  formState,
  agentAvatar,
  agentStatus,
  theme,
  onUpdateField,
  onRunCommand,
  onClearWidget,
}: WidgetCardProps) {
  const { t } = useTranslation();
  const [saveState, setSaveState] = useState<"idle" | "saving" | "saved" | "error">("idle");
  const [saveError, setSaveError] = useState<string | null>(null);
  const isLever = widget.kind === "lever";

  const handleSavePreset = async () => {
    setSaveState("saving");
    setSaveError(null);
    try {
      await saveBurstPreset(widget);
      setSaveState("saved");
      window.setTimeout(() => setSaveState("idle"), 1800);
    } catch (err: unknown) {
      setSaveState("error");
      setSaveError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <div
      className={`rounded-2xl border bg-[var(--pb-elevated)] p-3.5 shadow-[var(--pb-shadow-sm)] transition-colors ${
        isLever ? "border-[var(--pb-accent)]/30" : "border-[var(--pb-border)]"
      }`}
    >
      {/* Widget Header */}
      <div className="mb-2.5 flex items-start justify-between gap-2">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5">
            <span className="truncate text-[12.5px] font-semibold tracking-tight text-[var(--pb-text)]">
              {widget.title}
            </span>
          </div>
          <div className="mt-1 flex flex-wrap items-center gap-1.5">
            {isLever && (
              <>
                <span className="inline-flex items-center gap-1 rounded-md border border-[var(--pb-accent)]/30 bg-[var(--pb-accent-soft)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--pb-accent)]">
                  <ShieldCheck className="h-2.5 w-2.5" />
                  Lever
                </span>
                <span
                  className="inline-flex items-center gap-1 rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[9.5px] text-[var(--pb-text-muted)]"
                  title={t("burst.pinnedLever")}
                >
                  <Pin className="h-2.5 w-2.5 text-[var(--pb-text-faint)]" />
                  .pineburst.json
                </span>
              </>
            )}
            {!isLever && widget.scope === "global" && (
              <span className="inline-flex items-center gap-1 rounded-md bg-[var(--pb-accent-soft)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--pb-accent)]">
                <Globe className="h-2.5 w-2.5" />
                Global
              </span>
            )}
            {widget.scope === "agent" && (
              <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-[var(--pb-text-muted)]">
                <FruitAvatar
                  fruit={agentAvatar}
                  agentId={widget.agent_id ?? widget.agent_name ?? "agent"}
                  size={15}
                  expression={statusToFruitExpression(agentStatus)}
                  className="shrink-0"
                />
                <span className="truncate">
                  {widget.agent_name ?? widget.agent_id ?? "Agent"}
                </span>
              </span>
            )}
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-0.5">
          <button
            type="button"
            onClick={() => void handleSavePreset()}
            disabled={saveState === "saving"}
            className="inline-flex items-center gap-1 rounded-lg px-1.5 py-1 text-[10.5px] font-medium text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95 disabled:opacity-50"
            title={t("burst.savePreset")}
          >
            {saveState === "saved" ? (
              <>
                <Check className="h-3 w-3 text-[var(--pb-accent)]" />
                <span className="text-[var(--pb-accent)]">
                  {t("settings.saved")}
                </span>
              </>
            ) : (
              <>
                <Bookmark className="h-3 w-3" />
                <span>{t("common.save")}</span>
              </>
            )}
          </button>
          <button
            type="button"
            onClick={() => onClearWidget(widget.widget_id)}
            className="inline-flex items-center justify-center rounded-lg p-1 text-[var(--pb-text-faint)] transition-all hover:bg-[var(--pb-danger-soft)] hover:text-[var(--pb-danger)] active:scale-95"
            title={t("burst.clear")}
            aria-label={`${t("burst.clear")} ${widget.title}`}
          >
            <Trash2 className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {saveError && (
        <div className="mb-2.5 rounded-xl border border-[var(--pb-danger)]/30 bg-[var(--pb-danger-soft)] px-2.5 py-1.5 text-[11px] text-[var(--pb-danger)]">
          {t("common.error")}: {saveError}
        </div>
      )}

      {/* Widget Components */}
      <div className="space-y-2.5">
        {widget.components.map((comp, idx) => {
          const key = `${comp.type}-${"id" in comp && comp.id ? comp.id : idx}-${idx}`;

          switch (comp.type) {
            case "button":
              return (
                <button
                  key={key}
                  type="button"
                  onClick={() =>
                    onRunCommand({
                      widget_id: widget.widget_id,
                      label: comp.label,
                      command: comp.command,
                      cwd: comp.cwd ?? undefined,
                      inputs: { ...formState },
                      destructive: comp.destructive,
                    })
                  }
                  title={comp.command}
                  className={`flex w-full items-center justify-center gap-1.5 rounded-xl px-2.5 py-1.5 text-xs font-medium transition-all active:scale-95 ${getButtonVariantClass(
                    comp.variant,
                    comp.destructive,
                  )}`}
                >
                  {comp.destructive ? (
                    <ShieldAlert className="h-3.5 w-3.5 shrink-0" />
                  ) : isLever ? (
                    <Play className="h-3 w-3 shrink-0" />
                  ) : null}
                  <span className="truncate">{comp.label}</span>
                </button>
              );

            case "checkbox": {
              const checked = Boolean(formState[comp.id]);
              return (
                <label
                  key={key}
                  className="flex cursor-pointer items-start gap-2.5 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)]/70 px-2.5 py-2 transition-colors hover:bg-[var(--pb-hover)]"
                >
                  <input
                    type="checkbox"
                    checked={checked}
                    onChange={(e) => onUpdateField(comp.id, e.target.checked)}
                    className="mt-0.5 h-3.5 w-3.5 rounded border-[var(--pb-border-strong)] accent-[var(--pb-accent)]"
                  />
                  <div className="min-w-0 flex-1">
                    <div className="text-xs font-medium text-[var(--pb-text)]">
                      {comp.label}
                    </div>
                    {comp.description && (
                      <div className="mt-0.5 text-[11px] leading-snug text-[var(--pb-text-muted)]">
                        {comp.description}
                      </div>
                    )}
                  </div>
                </label>
              );
            }

            case "input": {
              const val = String(formState[comp.id] ?? "");
              return (
                <label key={key} className="block space-y-1">
                  <span className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                    {comp.label}
                  </span>
                  <input
                    type="text"
                    value={val}
                    placeholder={comp.placeholder ?? ""}
                    onChange={(e) => onUpdateField(comp.id, e.target.value)}
                    className="w-full rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] px-2.5 py-1.5 font-mono text-xs text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-text-muted)] focus:outline-none"
                  />
                </label>
              );
            }

            case "select": {
              const val = String(formState[comp.id] ?? "");
              return (
                <label key={key} className="block space-y-1">
                  <span className="block text-[11px] font-medium text-[var(--pb-text-muted)]">
                    {comp.label}
                  </span>
                  <select
                    value={val}
                    onChange={(e) => onUpdateField(comp.id, e.target.value)}
                    className="w-full rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] px-2.5 py-1.5 text-xs text-[var(--pb-text)] focus:border-[var(--pb-text-muted)] focus:outline-none"
                  >
                    {comp.options.map((option) => (
                      <option key={option} value={option}>
                        {option}
                      </option>
                    ))}
                  </select>
                </label>
              );
            }

            case "text":
              return (
                <div
                  key={key}
                  className={`rounded-lg border px-2.5 py-2 text-xs leading-relaxed ${getTextVariantClass(
                    comp.variant,
                  )}`}
                >
                  {renderInlineMarkdown(comp.content)}
                </div>
              );

            case "badge":
              return (
                <div key={key} className="flex flex-wrap items-center">
                  <span
                    className={`inline-flex items-center rounded-md border px-2 py-0.5 text-[11px] font-medium ${getBadgeVariantClass(
                      comp.variant,
                    )}`}
                  >
                    {comp.label}
                  </span>
                </div>
              );

            case "divider":
              return (
                <div key={key} className="flex items-center gap-2 py-0.5">
                  <div className="h-px flex-1 bg-[var(--pb-border)]" />
                  {comp.label && (
                    <span className="text-[10px] font-medium uppercase tracking-wider text-[var(--pb-text-faint)]">
                      {comp.label}
                    </span>
                  )}
                  <div className="h-px flex-1 bg-[var(--pb-border)]" />
                </div>
              );

            case "ui_resource":
              return (
                <McpAppSandbox
                  key={key}
                  uri={comp.uri}
                  html={comp.html}
                  height={comp.height ?? undefined}
                  widgetId={widget.widget_id}
                  onRunCommand={onRunCommand}
                  theme={theme}
                />
              );

            default:
              return null;
          }
        })}

        {(widget.ui_html || widget.ui_uri) && (
          <McpAppSandbox
            uri={widget.ui_uri ?? `ui://burst/${widget.widget_id}`}
            html={widget.ui_html}
            widgetId={widget.widget_id}
            onRunCommand={onRunCommand}
            theme={theme}
          />
        )}
      </div>
    </div>
  );
}

export function BurstPanel({
  widgets,
  collapsed,
  onToggleCollapse,
  onRunCommand,
  onClearWidget,
  onOpenPresets,
  selectedAgentId = null,
  agents = [],
  workers = [],
  workerJobs = [],
  races = [],
  tasteRules = [],
  speculativeInbox = [],
  onInspectFile,
  theme = "dark",
}: BurstPanelProps) {
  const { t } = useTranslation();
  const [formStates, setFormStates] = useState<Record<string, WidgetFormState>>(
    {},
  );

  useEffect(() => {
    setFormStates((prev) => {
      const next: Record<string, WidgetFormState> = {};
      for (const widget of widgets) {
        next[widget.widget_id] = buildDefaultFormState(
          widget.components,
          prev[widget.widget_id],
        );
      }
      return next;
    });
  }, [widgets]);

  const agentById = useMemo(() => {
    const map = new Map<string, AgentSession>();
    for (const agent of agents) {
      map.set(agent.id, agent);
    }
    return map;
  }, [agents]);

  const leverWidgets = useMemo(
    () => widgets.filter((w) => w.kind === "lever"),
    [widgets],
  );

  const globalWidgets = useMemo(
    () => widgets.filter((w) => w.scope === "global" && w.kind !== "lever"),
    [widgets],
  );

  const agentWidgets = useMemo(() => {
    const scoped = widgets.filter((w) => w.scope === "agent" && w.kind !== "lever");
    if (selectedAgentId) {
      return scoped.filter((w) => w.agent_id === selectedAgentId);
    }
    return scoped;
  }, [widgets, selectedAgentId]);

  const groupedAgentWidgets = useMemo(() => {
    if (selectedAgentId) {
      return [];
    }
    const groups = new Map<
      string,
      {
        key: string;
        name: string;
        color?: string;
        avatar?: string;
        status?: string;
        items: BurstWidget[];
      }
    >();
    for (const widget of agentWidgets) {
      const key = widget.agent_id ?? "__unassigned__";
      const session = widget.agent_id ? agentById.get(widget.agent_id) : undefined;
      const existing = groups.get(key);
      if (existing) {
        existing.items.push(widget);
      } else {
        groups.set(key, {
          key,
          name: session?.name ?? widget.agent_name ?? widget.agent_id ?? "Agent",
          color: session?.color,
          avatar: session?.avatar,
          status: session?.status,
          items: [widget],
        });
      }
    }
    return Array.from(groups.values());
  }, [agentWidgets, agentById, selectedAgentId]);

  const hiddenOtherAgentCount = useMemo(() => {
    if (!selectedAgentId) return 0;
    return widgets.filter(
      (w) =>
        w.kind !== "lever" &&
        w.scope === "agent" &&
        w.agent_id !== selectedAgentId,
    ).length;
  }, [widgets, selectedAgentId]);

  const handleUpdateField = (
    widgetId: string,
    fieldId: string,
    value: string | boolean,
  ) => {
    setFormStates((prev) => ({
      ...prev,
      [widgetId]: {
        ...(prev[widgetId] ?? {}),
        [fieldId]: value,
      },
    }));
  };

  if (collapsed) {
    return (
      <aside className="flex h-full w-10 shrink-0 flex-col items-center justify-between border-l border-[var(--pb-border)] bg-[var(--pb-surface)] py-3">
        <div className="flex flex-col items-center gap-3">
          <button
            type="button"
            onClick={onToggleCollapse}
            className="rounded-lg p-1.5 text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
            title={t("burst.title")}
            aria-label={t("burst.title")}
          >
            <ChevronLeft className="h-4 w-4" />
          </button>
          {widgets.length > 0 && (
            <span className="rounded-md border border-[var(--pb-border)] bg-[var(--pb-elevated)] px-1.5 py-0.5 font-mono text-[10px] font-semibold tabular-nums text-[var(--pb-text)]">
              {widgets.length}
            </span>
          )}
          <span
            className="select-none text-[10px] font-semibold uppercase tracking-widest text-[var(--pb-text-faint)]"
            style={{ writingMode: "vertical-rl" }}
          >
            {t("burst.title")}
          </span>
        </div>

        <button
          type="button"
          onClick={onOpenPresets}
          className="rounded-lg p-1.5 text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
          title="Presets & Hooks"
          aria-label="Presets & Hooks"
        >
          <SlidersHorizontal className="h-4 w-4" />
        </button>
      </aside>
    );
  }

  const visibleCount =
    leverWidgets.length + globalWidgets.length + agentWidgets.length;

  return (
    <aside className="flex h-full w-80 shrink-0 flex-col border-l border-[var(--pb-border)] bg-[var(--pb-surface)]">
      {/* Header */}
      <div className="flex h-10 shrink-0 items-center justify-between border-b border-[var(--pb-border)] px-3">
        <div className="flex items-center gap-2">
          <Layers className="h-3.5 w-3.5 text-[var(--pb-text-muted)]" />
          <span className="text-[12px] font-semibold tracking-tight text-[var(--pb-text)]">
            {t("burst.title")}
          </span>
          <span className="rounded bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] leading-none tabular-nums text-[var(--pb-text-muted)]">
            {visibleCount}
          </span>
        </div>
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={onOpenPresets}
            className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-elevated)] px-2 py-1 text-[11px] font-medium text-[var(--pb-text-muted)] shadow-[var(--pb-shadow-sm)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
          >
            <SlidersHorizontal className="h-3 w-3" />
            <span>Presets</span>
          </button>
          <button
            type="button"
            onClick={onToggleCollapse}
            className="rounded-lg p-1 text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
            title={t("common.close")}
            aria-label={t("common.close")}
          >
            <ChevronRight className="h-4 w-4" />
          </button>
        </div>
      </div>

      {/* Body */}
      <div className="flex-1 space-y-4 overflow-y-auto p-3">
        {/* Pineburst v2.0 Seatbelt Sections: Ready Inbox, Latest Decision, Race Scorecard, Taste Rules */}
        <SpeculativeInboxSection
          items={speculativeInbox}
          onInspectFile={onInspectFile}
        />
        <LatestDecisionHighlight
          jobs={workerJobs}
          onInspectFile={onInspectFile}
        />
        <RaceScorecardSection
          races={races}
          workers={workers}
          onInspectFile={onInspectFile}
        />
        <TasteCompilerSection rules={tasteRules} />

        {visibleCount === 0 ? (
          <div className="rounded-2xl border border-dashed border-[var(--pb-border-strong)] bg-[var(--pb-elevated)]/65 p-5 text-center">
            <div className="mx-auto mb-3 flex h-12 w-12 items-center justify-center rounded-2xl border border-[var(--pb-border)] bg-[var(--pb-surface)] shadow-[var(--pb-shadow-sm)]">
              <PineappleMascot expression="standby" size={30} />
            </div>
            <p className="text-xs font-semibold text-[var(--pb-text)]">
              {t("burst.emptyTitle")}
            </p>
            <p className="mt-1.5 text-[11px] leading-relaxed text-[var(--pb-text-muted)]">
              {t("burst.emptyHint")}
            </p>
            <div className="mt-2.5 flex items-center justify-center gap-2 text-[10.5px] text-[var(--pb-text-faint)]">
              <code className="rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text)]">
                pine_burst
              </code>
              <button
                type="button"
                onClick={onOpenPresets}
                className="font-medium text-[var(--pb-text)] underline decoration-[var(--pb-border-strong)] underline-offset-2 transition-all hover:text-[var(--pb-accent)] active:scale-95"
              >
                Presets &amp; Hooks
              </button>
            </div>
            {hiddenOtherAgentCount > 0 && (
              <p className="mt-2 text-[10.5px] tabular-nums text-[var(--pb-text-faint)]">
                ({hiddenOtherAgentCount} hidden)
              </p>
            )}
          </div>
        ) : (
          <>
            {/* Verification Levers */}
            {leverWidgets.length > 0 && (
              <section className="space-y-2">
                <div className="flex items-center justify-between px-0.5 text-[10.5px] font-semibold uppercase tracking-wider text-[var(--pb-text-faint)]">
                  <span className="inline-flex items-center gap-1.5">
                    <ShieldCheck className="h-3 w-3 text-[var(--pb-accent)]" />
                    <span>{t("burst.verificationLevers")}</span>
                  </span>
                  <span className="rounded bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] leading-none tabular-nums text-[var(--pb-text-muted)]">
                    {leverWidgets.length}
                  </span>
                </div>
                <div className="space-y-2.5">
                  {leverWidgets.map((widget) => {
                    const session = widget.agent_id
                      ? agentById.get(widget.agent_id)
                      : undefined;
                    return (
                      <WidgetCard
                        key={widget.widget_id}
                        widget={widget}
                        formState={formStates[widget.widget_id] ?? {}}
                        agentColor={session?.color}
                        agentAvatar={session?.avatar}
                        agentStatus={session?.status}
                        theme={theme}
                        onUpdateField={(fieldId, val) =>
                          handleUpdateField(widget.widget_id, fieldId, val)
                        }
                        onRunCommand={onRunCommand}
                        onClearWidget={onClearWidget}
                      />
                    );
                  })}
                </div>
              </section>
            )}

            {/* Global Toolbar */}
            {globalWidgets.length > 0 && (
              <section className="space-y-2">
                <div className="flex items-center gap-1.5 px-0.5 text-[10.5px] font-semibold uppercase tracking-wider text-[var(--pb-text-faint)]">
                  <Globe className="h-3 w-3 text-[var(--pb-accent)]" />
                  <span>{t("burst.actions")}</span>
                </div>
                <div className="space-y-2.5">
                  {globalWidgets.map((widget) => (
                    <WidgetCard
                      key={widget.widget_id}
                      widget={widget}
                      formState={formStates[widget.widget_id] ?? {}}
                      theme={theme}
                      onUpdateField={(fieldId, val) =>
                        handleUpdateField(widget.widget_id, fieldId, val)
                      }
                      onRunCommand={onRunCommand}
                      onClearWidget={onClearWidget}
                    />
                  ))}
                </div>
              </section>
            )}

            {/* Agent Widgets */}
            {agentWidgets.length > 0 && (
              <section className="space-y-2">
                <div className="flex items-center justify-between px-0.5 text-[10.5px] font-semibold uppercase tracking-wider text-[var(--pb-text-faint)]">
                  <span className="inline-flex items-center gap-1.5">
                    <User className="h-3 w-3 text-[var(--pb-text-muted)]" />
                    <span>{t("burst.actions")}</span>
                  </span>
                  {selectedAgentId && (
                    <span className="truncate font-mono text-[10px] normal-case text-[var(--pb-text-muted)]">
                      {agentById.get(selectedAgentId)?.name ?? selectedAgentId}
                    </span>
                  )}
                </div>

                {selectedAgentId ? (
                  <div className="space-y-2.5">
                    {agentWidgets.map((widget) => {
                      const session = widget.agent_id
                        ? agentById.get(widget.agent_id)
                        : undefined;
                      return (
                        <WidgetCard
                          key={widget.widget_id}
                          widget={widget}
                          formState={formStates[widget.widget_id] ?? {}}
                          agentColor={session?.color}
                          agentAvatar={session?.avatar}
                          agentStatus={session?.status}
                          theme={theme}
                          onUpdateField={(fieldId, val) =>
                            handleUpdateField(widget.widget_id, fieldId, val)
                          }
                          onRunCommand={onRunCommand}
                          onClearWidget={onClearWidget}
                        />
                      );
                    })}
                  </div>
                ) : (
                  <div className="space-y-3">
                    {groupedAgentWidgets.map((group) => (
                      <div key={group.key} className="space-y-2">
                        <div className="flex items-center gap-1.5 px-1 text-[11px] font-medium text-[var(--pb-text-muted)]">
                          <FruitAvatar
                            fruit={group.avatar}
                            agentId={group.key}
                            size={15}
                            expression={statusToFruitExpression(group.status)}
                            className="shrink-0"
                          />
                          <span className="truncate text-[var(--pb-text)]">
                            {group.name}
                          </span>
                          <span className="font-mono text-[10px] tabular-nums text-[var(--pb-text-faint)]">
                            ({group.items.length})
                          </span>
                        </div>
                        <div className="space-y-2.5">
                          {group.items.map((widget) => (
                            <WidgetCard
                              key={widget.widget_id}
                              widget={widget}
                              formState={formStates[widget.widget_id] ?? {}}
                              agentColor={group.color}
                              agentAvatar={group.avatar}
                              agentStatus={group.status}
                              theme={theme}
                              onUpdateField={(fieldId, val) =>
                                handleUpdateField(widget.widget_id, fieldId, val)
                              }
                              onRunCommand={onRunCommand}
                              onClearWidget={onClearWidget}
                            />
                          ))}
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </section>
            )}
          </>
        )}
      </div>
    </aside>
  );
}

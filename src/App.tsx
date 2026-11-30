import { useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import {
  BellOff,
  Check,
  ChevronDown,
  ClipboardCheck,
  Code2,
  Columns2,
  EyeOff,
  FolderGit2,
  GitBranch,
  Languages,
  Loader2,
  Moon,
  MessageSquareText,
  X,
  Pin,
  PinOff,
  RefreshCw,
  Search,
  SlidersHorizontal,
  Sparkles,
  Sun,
  Wrench,
  ShieldCheck,
  Wallet,
} from "lucide-react";
import { BranchCanvas } from "./components/BranchCanvas";
import { BurstPanel } from "./components/BurstPanel";
import { CodeViewer } from "./components/CodeViewer";
import { CopyToast } from "./components/CopyToast";
import { DestructiveConfirmModal } from "./components/DestructiveConfirmModal";
import {
  FruitAvatar,
  PineappleLogo,
  statusToFruitExpression,
} from "./components/FruitIcons";
import { HubSidebar } from "./components/HubSidebar";
import { OnboardingCard } from "./components/OnboardingCard";
import { PresetModal } from "./components/PresetModal";
import { SeatbeltFlowBar } from "./components/SeatbeltPanels";
import { StreamDrawer } from "./components/StreamDrawer";
import { UpdateModal } from "./components/UpdateModal";
import { WorkerSettingsModal } from "./components/WorkerSettingsModal";
import { LOCALE_LABELS, useTranslation, type LocaleCode } from "./i18n";
import {
  applyBurstPreset,
  cancelStream,
  clearBurst,
  deleteBurstPreset,
  getCliInstallStatus,
  getUpdateStatus,
  openLocation,
  queryBranch,
  subscribeUpdateEvents,
} from "./lib/api";
import type { CliInstallStatus, UpdateStatusPayload } from "./types/pineburst";
import {
  hubActions,
  useHubStore,
  type CenterMode,
} from "./store/useHubStore";
import {
  copyToClipboardForAgent,
  formatCodeForAgent,
  useAgentCopyDefault,
} from "./utils/agentCopy";

const LOCALE_OPTIONS: LocaleCode[] = ["en", "ko", "zh", "ja"];

export function App() {
  const state = useHubStore();
  const { t, locale, setLocale } = useTranslation();
  const [agentCopyDefault, setAgentCopyDefault] = useAgentCopyDefault();

  const [presetModalOpen, setPresetModalOpen] = useState(false);
  const [updateModalOpen, setUpdateModalOpen] = useState(false);
  const [updateStatus, setUpdateStatus] = useState<UpdateStatusPayload | null>(
    null,
  );
  const [workerModalOpen, setWorkerModalOpen] = useState(false);
  const [editingWorkerId, setEditingWorkerId] = useState<string | null>(null);
  const [projectMenuOpen, setProjectMenuOpen] = useState(false);
  const [switchingProjectId, setSwitchingProjectId] = useState<string | null>(
    null,
  );
  const [branchSymbolInput, setBranchSymbolInput] = useState("");
  const [branchLoading, setBranchLoading] = useState(false);
  const [branchError, setBranchError] = useState<string | null>(null);
  const [cliStatus, setCliStatus] = useState<CliInstallStatus | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());

  const projectMenuRef = useRef<HTMLDivElement | null>(null);
  const reviewsMenuRef = useRef<HTMLDetailsElement | null>(null);
  const openReviews = state.reviews.filter((review) => review.status === "open");
  const focusedJob = state.workerPool.jobs.find((job) => job.job_id === state.focusedJobId);
  const focusedWorker = focusedJob && state.workerPool.workers.find((worker) => worker.id === focusedJob.worker_id);

  useEffect(() => {
    const clearOnEscape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (reviewsMenuRef.current?.open) reviewsMenuRef.current.open = false;
      else if (state.focusedJobId) hubActions.focusJob(null);
    };
    window.addEventListener("keydown", clearOnEscape);
    return () => window.removeEventListener("keydown", clearOnEscape);
  }, [state.focusedJobId]);

  useEffect(() => {
    const id = window.setInterval(() => setNowMs(Date.now()), 30_000);
    return () => window.clearInterval(id);
  }, []);

  useEffect(() => {
    let active = true;
    void getUpdateStatus()
      .then((initial) => {
        if (active && initial) {
          setUpdateStatus(initial);
        }
      })
      .catch(() => {
        // ignore in browser mode
      });
    const unlisten = subscribeUpdateEvents((next) => {
      if (active) {
        setUpdateStatus(next);
      }
    });
    return () => {
      active = false;
      unlisten();
    };
  }, []);

  useEffect(() => {
    let active = true;
    void getCliInstallStatus()
      .then((status) => {
        if (active) setCliStatus(status);
      })
      .catch(() => {
        // ignore if hub is offline
      });
    return () => {
      active = false;
    };
  }, []);

  useEffect(() => {
    if (!projectMenuOpen) return;
    const onPointerDown = (e: MouseEvent) => {
      if (
        projectMenuRef.current &&
        !projectMenuRef.current.contains(e.target as Node)
      ) {
        setProjectMenuOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setProjectMenuOpen(false);
      }
    };
    window.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [projectMenuOpen]);

  const activeFilePath =
    state.activeFile?.path ?? state.activeLocation?.path ?? null;

  const activeAgent =
    (state.selectedAgentId
      ? state.agents.find((a) => a.id === state.selectedAgentId)
      : null) ??
    (state.activeLocation
      ? state.agents.find((a) => a.id === state.activeLocation?.agent_id)
      : null) ??
    null;

  // Global keyboard shortcuts: Cmd/Ctrl+K (Quick Ask) & Cmd/Ctrl+Shift+C (Agent Copy)
  useEffect(() => {
    const handleGlobalKeyDown = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey;
      if (!mod) return;
      const key = e.key.toLowerCase();

      if (key === "k" && !e.shiftKey && !e.altKey) {
        if (e.defaultPrevented) return;
        e.preventDefault();
        const fallbackCtx = activeFilePath
          ? {
              path: activeFilePath,
              start_line: state.activeLocation?.start_line ?? 1,
              end_line: state.activeLocation?.end_line ?? 1,
              branch:
                state.activeFile?.branch_name ??
                state.activeLocation?.branch_name ??
                null,
              snippet: null,
            }
          : null;
        hubActions.openQuickAsk(fallbackCtx);
        return;
      }

      if (key === "m" && e.shiftKey && !e.altKey) {
        if (e.defaultPrevented) return;
        e.preventDefault();
        hubActions.toggleUiMode();
        return;
      }

      if (key === "c" && e.shiftKey && !e.altKey) {
        if (e.defaultPrevented) return;
        const customEvt = new CustomEvent("pineburst:agent-copy", {
          cancelable: true,
        });
        const notIntercepted = window.dispatchEvent(customEvt);
        if (!notIntercepted) {
          e.preventDefault();
          return;
        }
        const selectedText = window.getSelection()?.toString() ?? "";
        if (selectedText.trim() && activeFilePath) {
          e.preventDefault();
          const formatted = formatCodeForAgent({
            path: activeFilePath,
            startLine: state.activeLocation?.start_line ?? 1,
            endLine: state.activeLocation?.end_line ?? 1,
            code: selectedText,
            language: state.activeFile?.language ?? null,
            branch:
              state.activeFile?.branch_name ??
              state.activeLocation?.branch_name ??
              null,
            worktree:
              state.activeFile?.worktree_path ??
              state.activeLocation?.worktree_path ??
              null,
          });
          void copyToClipboardForAgent(formatted, activeFilePath);
        } else if (state.activeFile && activeFilePath) {
          e.preventDefault();
          const lines = state.activeFile.content.split("\n");
          const startLine = Math.max(1, state.activeLocation?.start_line ?? 1);
          const endLine = Math.min(
            lines.length,
            Math.max(startLine, state.activeLocation?.end_line ?? Math.min(lines.length, startLine + 40)),
          );
          const snippet = lines.slice(startLine - 1, endLine).join("\n");
          const formatted = formatCodeForAgent({
            path: activeFilePath,
            startLine,
            endLine,
            code: snippet,
            language: state.activeFile.language,
            branch: state.activeFile.branch_name ?? null,
            worktree: state.activeFile.worktree_path ?? null,
          });
          void copyToClipboardForAgent(
            formatted,
            `${activeFilePath}:${startLine}-${endLine}`,
          );
        }
      }
    };

    window.addEventListener("keydown", handleGlobalKeyDown);
    return () => window.removeEventListener("keydown", handleGlobalKeyDown);
  }, [activeFilePath, state.activeFile, state.activeLocation]);

  const sortedProjects = useMemo(() => {
    return state.projectRegistry.projects
      .filter((p) => !p.hidden)
      .slice()
      .sort((a, b) => {
        if (a.is_active !== b.is_active) return a.is_active ? -1 : 1;
        if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
        const timeA = Date.parse(a.last_active_at);
        const timeB = Date.parse(b.last_active_at);
        if (!Number.isNaN(timeA) && !Number.isNaN(timeB) && timeB !== timeA) {
          return timeB - timeA;
        }
        return b.last_active_at.localeCompare(a.last_active_at);
      });
  }, [state.projectRegistry.projects]);

  const activeProject = useMemo(() => {
    return (
      state.projectRegistry.projects.find((p) => p.is_active) ??
      state.projectRegistry.projects.find(
        (p) => p.id === state.projectRegistry.active_project_id,
      ) ??
      null
    );
  }, [state.projectRegistry]);

  const workspaceBasename =
    activeProject?.name ||
    (state.workspaceRoot
      ? state.workspaceRoot.split(/[\\/]/).filter(Boolean).pop() ||
        state.workspaceRoot
      : t("common.loading"));

  const isWorkbenchMode = state.uiMode === "workbench";
  const proactiveEnabled =
    isWorkbenchMode &&
    (state.config.proactive?.enabled ?? state.proactiveStatus?.enabled ?? false);
  const gatekeeperEnabled =
    isWorkbenchMode && Boolean(state.config.gatekeeper?.enabled);
  const hooksEnabled = Boolean(state.config.hooks?.enabled);
  const branchFeatureEnabled =
    isWorkbenchMode &&
    Boolean(
      state.config.hooks?.enabled ||
        state.config.librarian?.enabled ||
        state.config.semantic_graph?.enabled ||
        state.activeBranch,
    );
  const runningLanesCount = state.workerPool.jobs.filter(
    (j) => j.status === "running" || j.status === "verifying",
  ).length;
  const readyDecisionCount =
    state.workerPool.jobs.filter((j) => j.decision_summary != null).length +
    state.speculativeInbox.filter((i) => i.status === "ready").length;
  const showCostSavings =
    state.config.cost_router?.track_estimated_savings !== false &&
    state.costSavings != null;
  const isStandbyWorkspace = (() => {
    const normalized = state.workspaceRoot
      .replace(/\\/g, "/")
      .replace(/\/+$/, "");
    return (
      normalized.endsWith("/.pineburst/standby") ||
      normalized.endsWith("/pineburst-standby")
    );
  })();
  const hasLeversOrPresets =
    state.config.presets.length > 0 ||
    state.widgets.some((w) => w.kind === "lever");
  const showOnboarding =
    state.connected &&
    !state.activeFile &&
    !state.activeLocation &&
    state.centerMode === "code" &&
    (isStandbyWorkspace ||
      (state.workerPool.workers.length === 0 && !hasLeversOrPresets));
  const isProactiveSnoozed = Boolean(
    state.proactiveStatus?.snoozed_until &&
      Date.parse(state.proactiveStatus.snoozed_until) > nowMs,
  );

  const handleInspectBranch = async (e: FormEvent) => {
    e.preventDefault();
    const symbolName = branchSymbolInput.trim();
    if (!activeFilePath || !symbolName) return;

    setBranchLoading(true);
    setBranchError(null);
    try {
      await queryBranch({
        path: activeFilePath,
        symbol_name: symbolName,
        depth: 1,
      });
      if (state.centerMode === "code") {
        hubActions.setCenterMode("split");
      }
    } catch (err: unknown) {
      setBranchError(err instanceof Error ? err.message : String(err));
    } finally {
      setBranchLoading(false);
    }
  };

  const breadcrumbs = activeFilePath ? activeFilePath.split("/") : [];

  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden bg-[var(--pb-bg)] text-[var(--pb-text)]">
      {/* Top Slim Status Header Bar */}
      <header className="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-[var(--pb-border)] bg-[var(--pb-surface)] px-3 select-none">
        <div className="flex min-w-0 items-center gap-2">
          <div className="flex shrink-0 items-center gap-2">
            <PineappleLogo className="h-5 w-5 shrink-0" />
            <span className="text-[13px] font-semibold tracking-[-0.01em] text-[var(--pb-text)]">
              {t("common.appName")}
            </span>
          </div>

          <span className="text-xs text-[var(--pb-text-faint)]">/</span>

          {/* Project Switcher Dropdown */}
          <div className="relative" ref={projectMenuRef}>
            <button
              type="button"
              onClick={() => setProjectMenuOpen((o) => !o)}
              aria-expanded={projectMenuOpen}
              aria-label={t("projects.switcherLabel")}
              title={state.workspaceRoot || t("projects.switcherLabel")}
              className="inline-flex h-7 max-w-[260px] items-center gap-1.5 rounded-lg border border-transparent px-2 text-[12px] font-medium text-[var(--pb-text)] transition-colors hover:border-[var(--pb-border)] hover:bg-[var(--pb-hover)] active:scale-95"
            >
              <FolderGit2 className="h-3.5 w-3.5 shrink-0 text-[var(--pb-text-muted)]" />
              <span className="truncate">{workspaceBasename}</span>
              {state.agents.length > 0 && (
                <span className="inline-flex shrink-0 items-center rounded-full bg-[var(--pb-accent-soft)] px-1.5 py-0.2 font-mono text-[10px] font-medium tabular-nums text-[var(--pb-accent)]">
                  {state.agents.length}
                </span>
              )}
              <ChevronDown className="h-3 w-3 shrink-0 text-[var(--pb-text-faint)]" />
            </button>

            {projectMenuOpen && (
              <div
                role="menu"
                aria-label={t("projects.switcherLabel")}
                className="absolute top-full left-0 z-50 mt-1.5 w-80 overflow-hidden rounded-2xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] p-1.5 shadow-[var(--pb-shadow-lg)]"
              >
                <div className="flex items-center justify-between px-2.5 py-1.5 text-[10.5px] font-semibold uppercase tracking-[0.06em] text-[var(--pb-text-muted)]">
                  <span>{t("projects.switcherLabel")}</span>
                  <span className="font-mono tabular-nums text-[var(--pb-text-faint)]">
                    {sortedProjects.length}
                  </span>
                </div>

                {sortedProjects.length === 0 ? (
                  <div className="px-3 py-4 text-center text-[11.5px] text-[var(--pb-text-faint)]">
                    {t("projects.noProjects")}
                  </div>
                ) : (
                  <div className="max-h-72 space-y-0.5 overflow-y-auto">
                    {sortedProjects.map((proj) => {
                      const isSwitching = switchingProjectId === proj.id;
                      return (
                        <div
                          key={proj.id}
                          role="menuitem"
                          tabIndex={0}
                          title={proj.root_path}
                          onClick={() => {
                            if (proj.is_active || isSwitching) {
                              setProjectMenuOpen(false);
                              return;
                            }
                            setSwitchingProjectId(proj.id);
                            void hubActions
                              .switchProject(proj.id)
                              .finally(() => {
                                setSwitchingProjectId(null);
                                setProjectMenuOpen(false);
                              });
                          }}
                          onKeyDown={(e) => {
                            if (e.key === "Enter" || e.key === " ") {
                              e.preventDefault();
                              if (!proj.is_active && !isSwitching) {
                                setSwitchingProjectId(proj.id);
                                void hubActions
                                  .switchProject(proj.id)
                                  .finally(() => {
                                    setSwitchingProjectId(null);
                                    setProjectMenuOpen(false);
                                  });
                              }
                            }
                          }}
                          className={`group flex cursor-pointer items-center justify-between gap-2 rounded-xl px-2.5 py-2 transition-colors ${
                            proj.is_active
                              ? "bg-[var(--pb-subtle)] text-[var(--pb-text)]"
                              : "text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                          }`}
                        >
                          <div className="min-w-0 flex-1 space-y-0.5">
                            <div className="flex items-center gap-1.5">
                              {isSwitching ? (
                                <Loader2 className="h-3 w-3 shrink-0 animate-spin text-[var(--pb-accent)]" />
                              ) : proj.is_active ? (
                                <Check className="h-3 w-3 shrink-0 text-[var(--pb-accent)]" />
                              ) : null}
                              <span className="truncate text-[12px] font-medium text-[var(--pb-text)]">
                                {proj.name}
                              </span>
                              {proj.is_active && (
                                <span className="shrink-0 rounded bg-[var(--pb-accent-soft)] px-1 py-0.2 text-[9.5px] font-medium text-[var(--pb-accent)]">
                                  {t("projects.active")}
                                </span>
                              )}
                              {proj.pinned && (
                                <span className="shrink-0 rounded bg-[var(--pb-subtle)] px-1 py-0.2 text-[9.5px] text-[var(--pb-text-faint)]">
                                  {t("projects.pinned")}
                                </span>
                              )}
                            </div>

                            <div className="flex items-center gap-1.5">
                              <span className="truncate font-mono text-[10px] text-[var(--pb-text-faint)]">
                                {proj.root_path}
                              </span>
                            </div>

                            {proj.active_agents.length > 0 && (
                              <div className="flex items-center gap-1 pt-0.5">
                                {proj.active_agents.slice(0, 5).map((badge) => (
                                  <span
                                    key={badge.id}
                                    title={`${badge.name} (${badge.status})`}
                                    className="inline-flex items-center rounded-full bg-[var(--pb-bg)] p-0.5"
                                  >
                                    <FruitAvatar
                                      fruit={badge.avatar}
                                      agentId={badge.id}
                                      expression={statusToFruitExpression(
                                        badge.status,
                                      )}
                                      size={14}
                                    />
                                  </span>
                                ))}
                              </div>
                            )}
                          </div>

                          <div className="flex shrink-0 items-center gap-0.5">
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation();
                                void hubActions.pinProject(
                                  proj.id,
                                  !proj.pinned,
                                );
                              }}
                              aria-label={
                                proj.pinned
                                  ? t("projects.unpin")
                                  : t("projects.pin")
                              }
                              title={
                                proj.pinned
                                  ? t("projects.unpin")
                                  : t("projects.pin")
                              }
                              className={`inline-flex h-6 w-6 items-center justify-center rounded-md transition-colors hover:bg-[var(--pb-bg)] ${
                                proj.pinned
                                  ? "text-[var(--pb-accent)]"
                                  : "text-[var(--pb-text-faint)] hover:text-[var(--pb-text)]"
                              }`}
                            >
                              {proj.pinned ? (
                                <PinOff className="h-3 w-3" />
                              ) : (
                                <Pin className="h-3 w-3" />
                              )}
                            </button>

                            {!proj.is_active && (
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  void hubActions.hideProject(proj.id, true);
                                }}
                                aria-label={t("projects.hide")}
                                title={t("projects.hide")}
                                className="inline-flex h-6 w-6 items-center justify-center rounded-md text-[var(--pb-text-faint)] transition-colors hover:bg-[var(--pb-bg)] hover:text-[var(--pb-text)]"
                              >
                                <EyeOff className="h-3 w-3" />
                              </button>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            )}
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {focusedJob && (
            <button type="button" onClick={() => hubActions.focusJob(null)}
              title={t("focus.clear")} aria-label={t("focus.clear")}
              className="flex max-w-44 items-center gap-1 rounded-md bg-[var(--pb-accent-soft)] px-2 py-1 text-[11px] text-[var(--pb-accent)]">
              <span className="truncate">
                {t("focus.label", { worker: focusedWorker?.display_name ?? focusedJob.worker_id,
                  branch: focusedJob.branch_name ?? t("focus.workspace") })}
              </span>
              <X className="h-3 w-3 shrink-0" />
            </button>
          )}
          <details ref={reviewsMenuRef} className="relative">
            <summary className="flex cursor-pointer list-none items-center gap-1 rounded-md px-2 py-1 text-[11px] text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)]">
              <MessageSquareText className="h-3.5 w-3.5" />
              {t("review.count", { count: openReviews.length })}
            </summary>
            <div className="absolute top-full right-0 z-50 mt-2 max-h-72 w-72 overflow-y-auto rounded-xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] p-1.5 shadow-[var(--pb-shadow-lg)]">
              {openReviews.length === 0 && (
                <p className="p-2 text-xs text-[var(--pb-text-muted)]">{t("review.empty")}</p>
              )}
              {[...openReviews].reverse().map((review) => (
                <button key={review.id} type="button" onClick={() => {
                  if (reviewsMenuRef.current) reviewsMenuRef.current.open = false;
                  if (state.focusedJobId !== review.job_id) hubActions.focusJob(null);
                  hubActions.jumpToLocation({ path: review.path, start_line: review.start_line, end_line: review.end_line,
                    branch_name: review.branch_name ?? undefined, worktree_path: review.worktree_path ?? undefined });
                }} className="block w-full rounded-md p-2 text-left hover:bg-[var(--pb-hover)]">
                  <span className="block truncate font-mono text-[10px] text-[var(--pb-accent)]">{review.path}:{review.start_line}</span>
                  <span className="line-clamp-2 text-xs text-[var(--pb-text)]">{review.comment}</span>
                </button>
              ))}
            </div>
          </details>
          {/* Proactive Companion Quick Toggle + Snooze 1h (hidden when proactive disabled) */}
          {proactiveEnabled && (
            <div className="hidden items-center gap-1 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)]/60 p-0.5 lg:inline-flex">
              <button
                type="button"
                onClick={() => void hubActions.toggleProactive(!proactiveEnabled)}
                title={`${t("proactive.title")}: ${proactiveEnabled ? t("common.enabled") : t("common.disabled")}`}
                className={`inline-flex h-6 items-center gap-1 rounded-md px-2 text-[11px] font-medium transition-transform active:scale-95 ${
                  proactiveEnabled
                    ? "bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]"
                    : "text-[var(--pb-text-faint)] hover:text-[var(--pb-text)]"
                }`}
              >
                <Sparkles className="h-3 w-3" />
                <span>Proactive</span>
              </button>

              <button
                type="button"
                onClick={() => void hubActions.snoozeProactive(60)}
                title={
                  isProactiveSnoozed
                    ? t("proactive.snoozed")
                    : `${t("proactive.snooze")} 1h`
                }
                className={`inline-flex h-6 items-center gap-1 rounded-md px-1.5 text-[10.5px] font-medium transition-transform active:scale-95 ${
                  isProactiveSnoozed
                    ? "bg-[var(--pb-warning-soft)] text-[var(--pb-warning)]"
                    : "text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                }`}
              >
                <BellOff className="h-3 w-3" />
                <span>
                  {isProactiveSnoozed
                    ? t("proactive.snoozed")
                    : `${t("proactive.snooze")} 1h`}
                </span>
              </button>
            </div>
          )}

          {/* FinOps Cost & Quota Router Savings Pill */}
          {showCostSavings && state.costSavings && (
            <div
              title={`Smart Cost Router: ${state.costSavings.total_routed_tasks} routed · ${state.costSavings.fast_downgraded_retries} downgraded retries · Speculative cap $${state.costSavings.daily_speculative_budget_usd.toFixed(2)}/day ($${state.costSavings.remaining_speculative_budget_usd.toFixed(2)} left)`}
              className="hidden h-7 items-center gap-1 rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-2 font-mono text-[10.5px] font-medium text-emerald-700 dark:text-emerald-300 lg:inline-flex"
            >
              <Wallet className="h-3 w-3 shrink-0" />
              <span>
                ${state.costSavings.estimated_saved_usd.toFixed(2)} ·{" "}
                {state.costSavings.estimated_saved_hours.toFixed(1)}h saved
              </span>
            </div>
          )}

          {/* Clean Mode / Power Workbench Mode Toggle (Cmd/Ctrl+Shift+M) */}
          <button
            type="button"
            onClick={() => hubActions.toggleUiMode()}
            title="Toggle Clean Mode vs Power Workbench (Cmd/Ctrl+Shift+M)"
            className={`inline-flex h-7 items-center gap-1 rounded-lg border px-2 text-[11px] font-medium transition-colors active:scale-95 ${
              isWorkbenchMode
                ? "border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] text-[var(--pb-text)]"
                : "border-[var(--pb-accent)]/35 bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]"
            }`}
          >
            {isWorkbenchMode ? (
              <>
                <Wrench className="h-3 w-3 shrink-0" />
                <span className="hidden sm:inline">Workbench</span>
              </>
            ) : (
              <>
                <ShieldCheck className="h-3 w-3 shrink-0" />
                <span className="hidden sm:inline">Clean</span>
              </>
            )}
          </button>

          {/* Agent-Friendly Copy (Cmd/Ctrl+C) Default Toggle */}
          <button
            type="button"
            onClick={() => setAgentCopyDefault(!agentCopyDefault)}
            aria-pressed={agentCopyDefault}
            title={`${t("copy.defaultEnabled")} — ${t("copy.defaultHint")}`}
            className={`hidden h-7 items-center gap-1 rounded-lg border px-2 text-[11px] font-medium transition-transform active:scale-95 sm:inline-flex ${
              agentCopyDefault
                ? "border-[var(--pb-accent)]/30 bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]"
                : "border-[var(--pb-border)] bg-transparent text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
            }`}
          >
            <ClipboardCheck className="h-3 w-3 shrink-0" />
            <span className="hidden xl:inline">{t("copy.forAgent")}</span>
          </button>

          {/* Language Switcher */}
          <div className="inline-flex h-7 items-center gap-1 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 text-[11px] text-[var(--pb-text-muted)]">
            <Languages className="h-3 w-3 shrink-0 text-[var(--pb-text-faint)]" />
            <select
              value={locale}
              onChange={(e) => setLocale(e.target.value as LocaleCode)}
              aria-label={t("common.language")}
              title={t("common.language")}
              className="bg-transparent text-[11px] font-medium text-[var(--pb-text)] focus:outline-none"
            >
              {LOCALE_OPTIONS.map((code) => (
                <option key={code} value={code}>
                  {LOCALE_LABELS[code]}
                </option>
              ))}
            </select>
          </div>

          {/* Calm Hub connection status + port */}
          <div
            className="inline-flex items-center gap-1.5 px-1.5 py-1 text-[11px] text-[var(--pb-text-muted)]"
            title={state.error ?? `Hub listening on 127.0.0.1:${state.hubPort}`}
          >
            <span
              className={`h-1.5 w-1.5 rounded-full ${
                state.connected
                  ? "bg-[var(--pb-accent)]"
                  : "bg-[var(--pb-danger)]"
              }`}
            />
            <span className="font-mono tabular-nums">:{state.hubPort}</span>
          </div>

          {!state.connected && (
            <button
              type="button"
              onClick={() => void hubActions.refreshSnapshot()}
              className="inline-flex h-7 items-center gap-1 rounded-md px-2 text-[11px] font-medium text-[var(--pb-text-muted)] transition-colors hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
              title={t("common.refresh")}
            >
              <RefreshCw className="h-3 w-3" />
              <span>{t("common.retry")}</span>
            </button>
          )}

          {/* Light / Dark Theme Switcher */}
          <button
            type="button"
            onClick={() => hubActions.toggleTheme()}
            className="inline-flex h-7 w-7 items-center justify-center rounded-md text-[var(--pb-text-muted)] transition-transform hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
            aria-label={
              state.theme === "dark"
                ? t("common.themeLight")
                : t("common.themeDark")
            }
            title={
              state.theme === "dark"
                ? t("common.themeLight")
                : t("common.themeDark")
            }
          >
            {state.theme === "dark" ? (
              <Sun className="h-3.5 w-3.5" />
            ) : (
              <Moon className="h-3.5 w-3.5" />
            )}
          </button>

          {/* Settings / Presets & Advanced Modules modal trigger */}
          <button
            type="button"
            onClick={() => setPresetModalOpen(true)}
            className="inline-flex h-7 items-center gap-1.5 rounded-md px-2 text-[11.5px] font-medium text-[var(--pb-text-muted)] transition-transform hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
          >
            <SlidersHorizontal className="h-3.5 w-3.5" />
            <span className="hidden md:inline">{t("settings.title")}</span>
            {cliStatus && !cliStatus.installed && (
              <span
                className="h-1.5 w-1.5 rounded-full bg-[var(--pb-warning)]"
                title={t("settings.cliNotInstalled")}
              />
            )}
          </button>

          {/* App Version & Auto-Update trigger */}
          <button
            type="button"
            onClick={() => setUpdateModalOpen(true)}
            className={`inline-flex h-7 items-center gap-1.5 rounded-md px-2 text-[11px] font-mono transition-colors active:scale-95 ${
              updateStatus?.status === "available"
                ? "bg-[var(--pb-accent)]/15 font-semibold text-[var(--pb-accent)] hover:bg-[var(--pb-accent)]/25"
                : "text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
            }`}
            title={t("updater.title")}
          >
            {updateStatus?.status === "available" &&
            updateStatus.available_version ? (
              <>
                <span className="h-1.5 w-1.5 rounded-full bg-[var(--pb-accent)]" />
                <span>
                  {t("updater.badgeAvailable", {
                    version: updateStatus.available_version,
                  })}
                </span>
              </>
            ) : (
              <span>v{updateStatus?.current_version ?? "0.0.2"}</span>
            )}
          </button>
        </div>
      </header>

      {/* Surface Compression 4-Step Flow Bar (Clean Mode) */}
      {!isWorkbenchMode && (
        <SeatbeltFlowBar
          inboxCount={state.speculativeInbox.filter((i) => i.status === "ready").length}
          runningLanesCount={runningLanesCount}
          readyDecisionCount={readyDecisionCount}
          onSelectStep={(step) => {
            if (step === "inbox" || step === "lanes") {
              hubActions.setBurstCollapsed(false);
            } else if (step === "decision" || step === "land") {
              hubActions.setActiveHubTab("board");
            }
          }}
        />
      )}

      {/* Main 3-Column Row (Hub Sidebar | Center Workbench | Burst Panel) */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        {/* Left Slot: Hub */}
        <HubSidebar
          agents={state.agents}
          selectedAgentId={state.selectedAgentId}
          followMode={state.followMode}
          history={state.history}
          activeLocation={state.activeLocation}
          board={state.board}
          focusedJobId={state.focusedJobId}
          onFocusJob={hubActions.focusJob}
          onOpenStream={(runId) => {
            hubActions.setActiveStreamId(runId);
            hubActions.setStreamDrawerOpen(true);
          }}
          trajectory={state.trajectory}
          worktreeDiffs={state.worktreeDiffs}
          activeFilePath={activeFilePath}
          workerPool={state.workerPool}
          activeTab={state.activeHubTab}
          leases={state.leases}
          gatekeeperEnabled={gatekeeperEnabled}
          hooksEnabled={hooksEnabled}
          proactiveEnabled={proactiveEnabled}
          pulsesCount={state.pulses.length}
          proactiveStatus={state.proactiveStatus}
          activePlaybook={state.activePlaybook}
          qaHistory={state.qaHistory}
          askContext={state.askContext}
          askFocusNonce={state.askFocusNonce}
          onTabChange={(tab) => hubActions.setActiveHubTab(tab)}
          onSelectLocation={(loc) => hubActions.selectLocation(loc)}
          onJumpToLocation={(params) => hubActions.jumpToLocation(params)}
          onPostBoard={(req) => hubActions.postBoard(req)}
          onRerunVerify={(workerId, req) =>
            hubActions.rerunWorkerVerify(workerId, req)
          }
          onViewDiff={(path, workerId, worktreePath) =>
            hubActions.viewWorkerDiff(path, workerId, worktreePath)
          }
          onOpenWorkerSettings={(workerId) => {
            setEditingWorkerId(workerId);
            setWorkerModalOpen(true);
          }}
          onReleaseLease={(leaseId) => hubActions.releaseLease(leaseId)}
          onApproveTidyPlan={(planId, approved) =>
            hubActions.approveTidyPlan(planId, approved)
          }
          onMuteProactiveTrigger={(triggerId, muted) =>
            hubActions.muteProactiveTrigger(triggerId, muted)
          }
          onDispatchWorker={(req) => hubActions.dispatchStandbyWorker(req)}
          onAsk={(req) => hubActions.ask(req)}
          onPinQa={(id, pinned) => hubActions.pinQa(id, pinned)}
          onDeleteQa={(id) => hubActions.deleteQa(id)}
          onClearAskContext={() => hubActions.setAskContext(null)}
        />

        {/* Center Slot: Toolbar + CodeViewer / BranchCanvas */}
        <main className="flex min-w-0 flex-1 flex-col bg-[var(--pb-bg)]">
          {/* Center Toolbar */}
          <div className="flex h-10 shrink-0 items-center justify-between gap-3 border-b border-[var(--pb-border)] bg-[var(--pb-bg)] px-3">
            <div className="flex min-w-0 items-center gap-2.5">
              {/* Code | Branch | Split Segmented Toggle */}
              <div
                className="inline-flex shrink-0 items-center rounded-lg bg-[var(--pb-subtle)] p-0.5 text-[11.5px]"
                role="group"
                aria-label="Center View Mode"
              >
                {(
                  [
                    { id: "code", label: t("code.title"), icon: Code2 },
                    ...(branchFeatureEnabled
                      ? [
                          {
                            id: "branch" as const,
                            label: t("branch.title"),
                            icon: GitBranch,
                          },
                          {
                            id: "split" as const,
                            label: "Split",
                            icon: Columns2,
                          },
                        ]
                      : []),
                  ] as Array<{
                    id: CenterMode;
                    label: string;
                    icon: typeof Code2;
                  }>
                ).map(({ id, label, icon: Icon }) => (
                  <button
                    key={id}
                    type="button"
                    onClick={() => hubActions.setCenterMode(id)}
                    className={`inline-flex items-center gap-1.5 rounded-md px-2 py-0.5 font-medium transition-colors ${
                      state.centerMode === id
                        ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                        : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
                    }`}
                  >
                    <Icon className="h-3 w-3" />
                    {label}
                  </button>
                ))}
              </div>

              {/* File Path Breadcrumb + Line Range */}
              <div className="flex min-w-0 items-center gap-1 overflow-hidden font-mono text-[11.5px]">
                {breadcrumbs.length > 0 ? (
                  <>
                    <div className="flex min-w-0 items-center gap-1 truncate">
                      {breadcrumbs.map((segment, i) => {
                        const isLast = i === breadcrumbs.length - 1;
                        return (
                          <span
                            key={`${segment}-${i}`}
                            className="flex items-center gap-1 truncate"
                          >
                            {i > 0 && (
                              <span className="text-[var(--pb-text-faint)]">
                                /
                              </span>
                            )}
                            <span
                              className={
                                isLast
                                  ? "truncate font-medium text-[var(--pb-text)]"
                                  : "truncate text-[var(--pb-text-muted)]"
                              }
                            >
                              {segment}
                            </span>
                          </span>
                        );
                      })}
                    </div>
                    {state.activeLocation &&
                      state.activeLocation.path === activeFilePath && (
                        <span className="ml-1.5 shrink-0 rounded-md bg-[var(--pb-subtle)] px-1.5 py-0.5 text-[10.5px] tabular-nums text-[var(--pb-text-muted)]">
                          {t("code.linesRange", {
                            start: state.activeLocation.start_line,
                            end: state.activeLocation.end_line,
                          })}
                        </span>
                      )}
                  </>
                ) : (
                  <span className="font-sans text-xs text-[var(--pb-text-faint)]">
                    {t("code.noFileOpen")}
                  </span>
                )}
              </div>
            </div>

            {/* Right Toolbar: Quick Inspect Branch + Active Agent Indicator */}
            <div className="flex shrink-0 items-center gap-2">
              {branchFeatureEnabled && (
              <form
                onSubmit={(e) => void handleInspectBranch(e)}
                className="hidden items-center gap-1.5 md:flex"
              >
                <div className="relative flex items-center">
                  <Search className="pointer-events-none absolute left-2 h-3 w-3 text-[var(--pb-text-faint)]" />
                  <input
                    type="text"
                    value={branchSymbolInput}
                    onChange={(e) => setBranchSymbolInput(e.target.value)}
                    placeholder={
                      activeFilePath ? "Symbol in file..." : t("code.noFileOpen")
                    }
                    disabled={!activeFilePath || branchLoading}
                    className="h-7 w-40 rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] pr-2 pl-6 font-mono text-[11px] text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-border-strong)] focus:bg-[var(--pb-elevated)] focus:outline-none disabled:opacity-45"
                  />
                </div>
                <button
                  type="submit"
                  disabled={
                    !activeFilePath ||
                    !branchSymbolInput.trim() ||
                    branchLoading
                  }
                  className="inline-flex h-7 items-center gap-1 rounded-md border border-[var(--pb-border)] bg-transparent px-2 text-[11px] font-medium text-[var(--pb-text-muted)] transition-transform hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95 disabled:cursor-not-allowed disabled:opacity-40"
                  title={
                    branchError ??
                    "Trace references & call hierarchy for symbol in current file"
                  }
                >
                  {branchLoading ? (
                    <Loader2 className="h-3 w-3 animate-spin" />
                  ) : (
                    <GitBranch className="h-3 w-3" />
                  )}
                  <span>{t("branch.title")}</span>
                </button>
              </form>
              )}

              {branchFeatureEnabled && branchError && (
                <span
                  className="max-w-[160px] truncate text-[10.5px] text-[var(--pb-danger)]"
                  title={branchError}
                >
                  {branchError}
                </span>
              )}

              {activeAgent && (
                <div
                  className="inline-flex items-center gap-1.5 rounded-md px-1.5 py-0.5 text-[11.5px] text-[var(--pb-text)]"
                  title={`${activeAgent.name} (${activeAgent.status})`}
                >
                  <FruitAvatar
                    fruit={activeAgent.avatar}
                    agentId={activeAgent.id}
                    expression={statusToFruitExpression(activeAgent.status)}
                    size={15}
                    className="shrink-0"
                  />
                  <span className="max-w-[110px] truncate font-medium">
                    {activeAgent.name}
                  </span>
                </div>
              )}
            </div>
          </div>

          {/* Center Content Area */}
          <div className="flex min-h-0 flex-1 overflow-hidden">
            {showOnboarding ? (
              <div className="min-h-0 min-w-0 flex-1">
                <OnboardingCard
                  workspaceRoot={state.workspaceRoot}
                  config={state.config}
                  projects={sortedProjects}
                  onUpdateConfig={(next) =>
                    hubActions.updateWorkspaceConfig(next)
                  }
                  onSwitchWorkspace={(root) =>
                    hubActions.switchWorkspace(root)
                  }
                  onOpenWorkerSettings={() => {
                    setEditingWorkerId(null);
                    setWorkerModalOpen(true);
                  }}
                />
              </div>
            ) : (
              <>
                {(state.centerMode === "code" || state.centerMode === "split") && (
                  <div
                    className={`min-h-0 min-w-0 flex-1 ${
                      state.centerMode === "split"
                        ? "border-r border-[var(--pb-border)]"
                        : ""
                    }`}
                  >
                    <CodeViewer
                      file={state.activeFile}
                      location={state.activeLocation}
                      pulses={state.pulses}
                      replayEvent={state.replayEvent}
                      agents={state.agents}
                      theme={state.theme}
                      onQuickAsk={(ctx) => hubActions.openQuickAsk(ctx)}
                      reviews={state.reviews}
                      focusedJobId={state.focusedJobId}
                      onCreateReview={hubActions.addReview}
                      diffs={state.diffs}
                      worktreeDiffs={state.worktreeDiffs}
                      catalogEntries={state.catalog?.entries ?? []}
                      onOpenFile={(path, worktreePath) => {
                        hubActions.jumpToLocation({
                          path,
                          start_line: 1,
                          end_line: 1,
                          worktree_path: worktreePath ?? null,
                        });
                      }}
                      onGraphSymbol={
                        branchFeatureEnabled
                          ? (path, symbolName) => {
                              setBranchSymbolInput(symbolName);
                              setBranchLoading(true);
                              setBranchError(null);
                              void queryBranch({
                                path,
                                symbol_name: symbolName,
                                depth: 1,
                              })
                                .then(() => {
                                  if (state.centerMode === "code") {
                                    hubActions.setCenterMode("branch");
                                  }
                                })
                                .catch((err) => {
                                  setBranchError(
                                    err instanceof Error
                                      ? err.message
                                      : String(err),
                                  );
                                })
                                .finally(() => setBranchLoading(false));
                            }
                          : undefined
                      }
                    />
                  </div>
                )}

                {branchFeatureEnabled &&
                  (state.centerMode === "branch" ||
                    state.centerMode === "split") && (
                    <div className="min-h-0 min-w-0 flex-1">
                      <BranchCanvas
                        graph={state.activeBranch}
                        activeFilePath={activeFilePath}
                        trajectory={state.trajectory}
                        agents={state.agents}
                        theme={state.theme}
                        catalogEntries={state.catalog?.entries ?? []}
                        changedPaths={Object.entries(state.diffs)
                          .filter(([, list]) => list.length > 0)
                          .map(([p]) => p)}
                        onReplayEvent={(ev) => hubActions.setReplayEvent(ev)}
                        onSelectNode={(node) => {
                          if (state.centerMode === "branch") {
                            hubActions.setCenterMode("code");
                          }
                          void openLocation({
                            path: node.path,
                            start_line: node.start_line,
                            end_line: node.end_line,
                            title: node.label,
                          });
                        }}
                      />
                    </div>
                  )}
              </>
            )}
          </div>
        </main>

        {/* Right Slot: Burst */}
        <BurstPanel
          widgets={state.widgets}
          collapsed={state.burstCollapsed}
          selectedAgentId={state.selectedAgentId}
          agents={state.agents}
          workers={state.workerPool.workers}
          workerJobs={state.workerPool.jobs}
          races={state.races}
          tasteRules={state.tasteRules}
          speculativeInbox={state.speculativeInbox}
          onInspectFile={(path, worktreePath) => {
            hubActions.jumpToLocation({
              path,
              start_line: 1,
              end_line: 1,
              worktree_path: worktreePath ?? undefined,
            });
          }}
          theme={state.theme}
          onToggleCollapse={() =>
            hubActions.setBurstCollapsed(!state.burstCollapsed)
          }
          onRunCommand={(req) => void hubActions.requestRunCommand(req)}
          onClearWidget={(id) => void clearBurst(id)}
          onOpenPresets={() => setPresetModalOpen(true)}
        />
      </div>

      {/* Bottom Slot: Stream Drawer */}
      <StreamDrawer
        open={state.streamDrawerOpen}
        streams={state.streams}
        activeStreamId={state.activeStreamId}
        commandError={state.commandError}
        onToggleOpen={() =>
          hubActions.setStreamDrawerOpen(!state.streamDrawerOpen)
        }
        onSelectStream={(id) => hubActions.setActiveStreamId(id)}
        onCancelStream={(id) => void cancelStream(id)}
        onRerunStream={(run) => void hubActions.rerunStream(run)}
        onClearFinished={() => hubActions.clearFinishedStreams()}
        onDismissError={() => hubActions.clearCommandError()}
      />

      {/* Modals */}
      <PresetModal
        open={presetModalOpen}
        presets={state.config.presets}
        config={state.config}
        cliStatus={cliStatus}
        onCliStatusChange={setCliStatus}
        onUpdateConfig={(next) => hubActions.updateWorkspaceConfig(next)}
        hubPort={state.hubPort}
        workspaceRoot={state.workspaceRoot}
        onClose={() => setPresetModalOpen(false)}
        onApplyPreset={(id) => {
          void applyBurstPreset(id);
          setPresetModalOpen(false);
        }}
        onDeletePreset={(id) => void deleteBurstPreset(id)}
      />

      <DestructiveConfirmModal
        pendingRequest={state.pendingDestructive}
        workspaceRoot={state.workspaceRoot}
        extraPatterns={state.config.hooks.destructive_patterns}
        onCancel={() => hubActions.cancelPendingDestructive()}
        onConfirm={() => void hubActions.confirmPendingDestructive()}
      />

      <WorkerSettingsModal
        open={workerModalOpen}
        workers={state.workerPool.workers}
        initialWorkerId={editingWorkerId}
        onClose={() => setWorkerModalOpen(false)}
      />

      <UpdateModal
        open={updateModalOpen}
        status={updateStatus}
        onStatusChange={setUpdateStatus}
        onClose={() => setUpdateModalOpen(false)}
      />

      {/* Bottom Agent-Copy Confirmation Toast */}
      <CopyToast />
    </div>
  );
}

export default App;

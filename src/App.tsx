import {
  ChevronDown,
  Code2,
  Columns2,
  GitBranch,
  Moon,
  SlidersHorizontal,
  Sun,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { displayQuestion, extractAnswerPathRefs } from "./components/AskPanel";
import { BranchCanvas } from "./components/BranchCanvas";
import { CodeViewer } from "./components/CodeViewer";
import { CopyToast } from "./components/CopyToast";
import { DestructiveConfirmModal } from "./components/DestructiveConfirmModal";
import { PineappleLogo } from "./components/FruitIcons";
import { HubSidebar } from "./components/HubSidebar";
import { OnboardingCard } from "./components/OnboardingCard";
import { SettingsModal } from "./components/SettingsModal";
import { StreamDrawer } from "./components/StreamDrawer";
import { UpdateModal } from "./components/UpdateModal";
import { VerificationBar } from "./components/VerificationBar";
import { WorkerSettingsModal } from "./components/WorkerSettingsModal";
import { useTranslation } from "./i18n";
import {
  cancelStream,
  getUpdateStatus,
  openLocation,
  queryBranch,
  saveResearch,
  subscribeUpdateEvents,
} from "./lib/api";
import { hubActions, useHubStore } from "./store/useHubStore";
import type {
  QaEntry,
  SemanticNode,
  UpdateStatusPayload,
} from "./types/pineburst";
import {
  copyToClipboardForAgent,
  formatCodeForAgent,
  showToastMessage,
} from "./utils/agentCopy";

export function App() {
  const state = useHubStore();
  const { t } = useTranslation();

  const [settingsOpen, setSettingsOpen] = useState(false);
  const [updateModalOpen, setUpdateModalOpen] = useState(false);
  const [updateStatus, setUpdateStatus] = useState<UpdateStatusPayload | null>(
    null,
  );
  const [workerModalOpen, setWorkerModalOpen] = useState(false);
  const [editingWorkerId, setEditingWorkerId] = useState<string | null>(null);
  const [folderPath, setFolderPath] = useState("");
  const [projectMenuOpen, setProjectMenuOpen] = useState(false);
  const [switchingProjectId, setSwitchingProjectId] = useState<string | null>(
    null,
  );
  const [requestedSemanticNode, setRequestedSemanticNode] = useState<{
    id: string;
    nonce: number;
  } | null>(null);

  useEffect(() => {
    if (state.connected && state.workspaceRoot)
      void hubActions.loadCatalog(false);
  }, [state.connected, state.workspaceRoot]);

  const projectMenuRef = useRef<HTMLDivElement | null>(null);
  const focusedJob = state.workerPool.jobs.find(
    (job) => job.job_id === state.focusedJobId,
  );
  const focusedWorker =
    focusedJob &&
    state.workerPool.workers.find(
      (worker) => worker.id === focusedJob.worker_id,
    );

  useEffect(() => {
    const clearOnEscape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (state.focusedJobId) hubActions.focusJob(null);
    };
    window.addEventListener("keydown", clearOnEscape);
    return () => window.removeEventListener("keydown", clearOnEscape);
  }, [state.focusedJobId]);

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
            Math.max(
              startLine,
              state.activeLocation?.end_line ??
                Math.min(lines.length, startLine + 40),
            ),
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

  const sortedProjects = [...state.projectRegistry.projects]
    .sort((a, b) => b.last_active_at.localeCompare(a.last_active_at))
    .slice(0, 10);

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
    state.config.levers.length > 0 ||
    state.widgets.some((w) => w.kind === "lever");
  const showOnboarding =
    state.connected &&
    !state.activeFile &&
    !state.activeLocation &&
    state.centerMode === "code" &&
    (isStandbyWorkspace ||
      (state.workerPool.workers.length === 0 && !hasLeversOrPresets));
  const handleAskSemanticNode = (node: SemanticNode) => {
    const firstEv = node.evidence[0];
    const evidenceLines = node.evidence
      .slice(0, 6)
      .map(
        (ev) =>
          `- ${ev.symbol_name} (@${ev.path}:${ev.start_line}-${ev.end_line})`,
      )
      .join("\n");
    const snippet = [
      `[${node.level.toUpperCase()}] ${node.label}`,
      node.summary,
      evidenceLines ? `Evidence:\n${evidenceLines}` : "",
    ]
      .filter(Boolean)
      .join("\n");
    hubActions.openQuickAsk({
      path: firstEv?.path ?? activeFilePath ?? node.label,
      start_line: firstEv?.start_line ?? 1,
      end_line: firstEv?.end_line ?? 1,
      branch: state.activeFile?.branch_name ?? null,
      snippet,
    });
  };

  const handleSaveQaAsResearch = async (qa: QaEntry) => {
    const refPaths = extractAnswerPathRefs(qa.answer).map((r) => r.path);
    const relatedSet = new Set<string>();
    if (qa.context?.path) relatedSet.add(qa.context.path);
    for (const p of refPaths) relatedSet.add(p);
    const doc = await saveResearch({
      topic: displayQuestion(qa.question).slice(0, 140),
      findings: qa.answer,
      related_paths: Array.from(relatedSet),
      tags: ["ask-qa"],
    });
    showToastMessage(t("ask.savedNoteToast", { path: doc.path }));
  };

  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden bg-[var(--pb-bg)] text-[var(--pb-text)]">
      {/* Top Slim Status Header Bar */}
      <header
        data-tauri-drag-region
        className="pb-header relative flex h-[38px] shrink-0 items-center justify-between gap-3 bg-[var(--pb-surface)] px-3 select-none"
      >
        <div className="flex min-w-0 items-center gap-2">
          <PineappleLogo size={19} />
          <div ref={projectMenuRef} className="relative">
            <button
              type="button"
              aria-expanded={projectMenuOpen}
              onClick={() => setProjectMenuOpen((v) => !v)}
              className="flex max-w-56 items-center gap-1.5 truncate rounded-md px-2 py-1 text-xs font-medium text-[var(--pb-text)] hover:bg-[var(--pb-hover)]"
            >
              {workspaceBasename}
              <ChevronDown className="h-3 w-3" />
            </button>
            {projectMenuOpen && (
              <div
                role="menu"
                className="pb-glass absolute left-0 top-8 z-40 w-72 rounded-xl p-2 shadow-xl"
              >
                <p className="px-2 py-1 text-[10px] text-[var(--pb-text-muted)]">
                  {t("refactor.recentFolders")}
                </p>
                {sortedProjects.map((project) => (
                  <button
                    key={project.id}
                    type="button"
                    role="menuitem"
                    disabled={switchingProjectId !== null}
                    onClick={() => {
                      setSwitchingProjectId(project.id);
                      void hubActions
                        .switchProject(project.id)
                        .then(() => setProjectMenuOpen(false))
                        .catch((e) => showToastMessage(String(e)))
                        .finally(() => setSwitchingProjectId(null));
                    }}
                    className="block w-full truncate rounded-lg px-2 py-2 text-left text-xs text-[var(--pb-text)] hover:bg-[var(--pb-hover)]"
                  >
                    <span className="block font-medium">{project.name}</span>
                    <span className="block truncate font-mono text-[10px] text-[var(--pb-text-faint)]">
                      {project.root_path}
                    </span>
                  </button>
                ))}
                <form
                  className="mt-2 flex gap-1"
                  onSubmit={(e) => {
                    e.preventDefault();
                    if (!folderPath.trim()) return;
                    void hubActions
                      .switchWorkspace(folderPath.trim())
                      .then(() => {
                        setProjectMenuOpen(false);
                        setFolderPath("");
                      })
                      .catch((e) => showToastMessage(String(e)));
                  }}
                >
                  <input
                    aria-label={t("refactor.openFolder")}
                    value={folderPath}
                    onChange={(e) => setFolderPath(e.target.value)}
                    placeholder="/path/to/repository"
                    className="min-w-0 flex-1 rounded-md bg-[var(--pb-bg)] px-2 py-1.5 font-mono text-[11px] text-[var(--pb-text)]"
                  />
                  <button className="rounded-md px-2 text-[var(--pb-accent)]">
                    ↵
                  </button>
                </form>
              </div>
            )}
          </div>
        </div>
        <nav
          className="absolute left-1/2 flex -translate-x-1/2 items-center gap-0.5 rounded-lg bg-[var(--pb-subtle)] p-0.5 text-[11px]"
          aria-label="View"
        >
          {(
            [
              { id: "code", label: "Code", Icon: Code2 },
              { id: "branch", label: "Graph", Icon: GitBranch },
              { id: "split", label: "Split", Icon: Columns2 },
            ] as const
          ).map(({ id, label, Icon }) => (
            <button
              key={id}
              type="button"
              aria-pressed={state.centerMode === id}
              onClick={() => hubActions.setCenterMode(id)}
              className={`inline-flex items-center gap-1 rounded-md px-3 py-1 ${state.centerMode === id ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-sm" : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"}`}
            >
              <Icon className="h-3 w-3" />
              {label}
            </button>
          ))}
        </nav>
        <div className="flex items-center gap-2">
          <span
            role="status"
            aria-label={state.connected ? "Hub connected" : "Hub disconnected"}
            title={state.error ?? `127.0.0.1:${state.hubPort}`}
            className={`h-1.5 w-1.5 rounded-full ${state.connected ? "bg-[var(--pb-accent)]" : "bg-[var(--pb-danger)]"}`}
          />
          <button
            type="button"
            aria-label={t("refactor.darkTheme")}
            onClick={() => hubActions.toggleTheme()}
            className="rounded p-1.5 text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)]"
          >
            {state.theme === "dark" ? (
              <Sun className="h-3.5 w-3.5" />
            ) : (
              <Moon className="h-3.5 w-3.5" />
            )}
          </button>
          <button
            type="button"
            aria-label={t("refactor.settings")}
            onClick={() => setSettingsOpen(true)}
            className="rounded p-1.5 text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)]"
          >
            <SlidersHorizontal className="h-3.5 w-3.5" />
          </button>
        </div>
      </header>

      <div className="flex min-h-0 flex-1 overflow-hidden">
        {/* Left Slot: Hub */}
        <HubSidebar
          workspaceRoot={state.workspaceRoot}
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
          hooksEnabled={Boolean(state.config.hooks.enabled)}
          pulsesCount={state.pulses.length}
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
          onDispatchWorker={(req) => hubActions.dispatchStandbyWorker(req)}
          onAsk={(req) => hubActions.ask(req)}
          onPinQa={(id, pinned) => hubActions.pinQa(id, pinned)}
          onDeleteQa={(id) => hubActions.deleteQa(id)}
          onClearAskContext={() => hubActions.setAskContext(null)}
          onSaveAsResearch={handleSaveQaAsResearch}
        />

        {/* Center Slot: Toolbar + CodeViewer / BranchCanvas */}
        <main className="flex min-w-0 flex-1 flex-col bg-[var(--pb-bg)]">
          <VerificationBar
            widgets={state.widgets}
            onRun={(req) => void hubActions.requestRunCommand(req)}
          />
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
                  onSwitchWorkspace={(root) => hubActions.switchWorkspace(root)}
                  onOpenWorkerSettings={() => {
                    setEditingWorkerId(null);
                    setWorkerModalOpen(true);
                  }}
                />
              </div>
            ) : (
              <>
                {(state.centerMode === "code" ||
                  state.centerMode === "split") && (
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
                      focusedJobId={state.focusedJobId}
                      onSteerFix={(context, instruction) =>
                        hubActions.steerFix(
                          context,
                          instruction,
                          focusedWorker?.id ??
                            state.selectedAgentId ??
                            undefined,
                        )
                      }
                      diffs={state.diffs}
                      worktreeDiffs={state.worktreeDiffs}
                      catalogEntries={state.catalog?.entries ?? []}
                      semanticGraph={state.semanticGraphs.workspace ?? null}
                      onJumpToSemanticNode={(nodeId) => {
                        if (state.centerMode === "code") {
                          hubActions.setCenterMode("split");
                        }
                        setRequestedSemanticNode((prev) => ({
                          id: nodeId,
                          nonce: (prev?.nonce ?? 0) + 1,
                        }));
                      }}
                      onOpenFile={(path, worktreePath) => {
                        hubActions.jumpToLocation({
                          path,
                          start_line: 1,
                          end_line: 1,
                          worktree_path: worktreePath ?? null,
                        });
                      }}
                      onGraphSymbol={(path, symbolName) => {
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
                            showToastMessage(String(err));
                          });
                      }}
                    />
                  </div>
                )}

                {(state.centerMode === "branch" ||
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
                      requestedSemanticNode={requestedSemanticNode}
                      onAskSemanticNode={handleAskSemanticNode}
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
      <SettingsModal
        open={settingsOpen}
        config={state.config}
        onClose={() => setSettingsOpen(false)}
        onSave={hubActions.updateWorkspaceConfig}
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
        workers={state.workerPool.workers.filter(
          (worker) => (worker.origin ?? "configured") === "configured",
        )}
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

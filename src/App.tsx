import { useState } from "react";
import { BranchCanvas } from "./components/BranchCanvas";
import { BurstPanel } from "./components/BurstPanel";
import { CodeViewer } from "./components/CodeViewer";
import { DestructiveConfirmModal } from "./components/DestructiveConfirmModal";
import { HubSidebar } from "./components/HubSidebar";
import { PresetModal } from "./components/PresetModal";
import { StreamDrawer } from "./components/StreamDrawer";
import {
  applyBurstPreset,
  cancelStream,
  clearBurst,
  deleteBurstPreset,
  openLocation,
  runBurstCommand,
} from "./lib/api";
import { hubActions, useHubStore } from "./store/useHubStore";
import type { RunCommandRequest } from "./types/pineburst";

export function App() {
  const state = useHubStore();
  const [presetModalOpen, setPresetModalOpen] = useState(false);
  const [pendingDestructive, setPendingDestructive] =
    useState<RunCommandRequest | null>(null);

  const handleRunCommand = (req: RunCommandRequest) => {
    if (req.destructive && !req.confirmed) {
      setPendingDestructive(req);
      return;
    }
    void runBurstCommand(req);
  };

  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden bg-zinc-950 text-zinc-100">
      <header className="flex h-10 shrink-0 items-center justify-between border-b border-zinc-800 bg-zinc-900/90 px-4">
        <div className="flex items-center gap-3">
          <span className="text-sm font-semibold tracking-tight text-emerald-400">
            Pineburst
          </span>
          <span className="font-mono text-xs text-zinc-500">
            {state.workspaceRoot || "Connecting..."}
          </span>
        </div>
        <div className="flex items-center gap-1 rounded border border-zinc-800 bg-zinc-950 p-0.5 text-xs">
          {(["code", "branch", "split"] as const).map((mode) => (
            <button
              key={mode}
              type="button"
              onClick={() => hubActions.setCenterMode(mode)}
              className={`rounded px-2.5 py-0.5 capitalize ${
                state.centerMode === mode
                  ? "bg-zinc-800 text-zinc-100"
                  : "text-zinc-400 hover:text-zinc-200"
              }`}
            >
              {mode}
            </button>
          ))}
        </div>
      </header>

      <div className="flex min-h-0 flex-1">
        <HubSidebar
          agents={state.agents}
          selectedAgentId={state.selectedAgentId}
          followMode={state.followMode}
          history={state.history}
          activeLocation={state.activeLocation}
        />

        <main className="flex min-w-0 flex-1">
          {(state.centerMode === "code" || state.centerMode === "split") && (
            <div className="min-w-0 flex-1 border-r border-zinc-800">
              <CodeViewer
                file={state.activeFile}
                location={state.activeLocation}
                pulses={state.pulses}
              />
            </div>
          )}
          {(state.centerMode === "branch" || state.centerMode === "split") && (
            <div className="min-w-0 flex-1">
              <BranchCanvas
                graph={state.activeBranch}
                onSelectNode={(node) => {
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
        </main>

        <BurstPanel
          widgets={state.widgets}
          collapsed={state.burstCollapsed}
          onToggleCollapse={() =>
            hubActions.setBurstCollapsed(!state.burstCollapsed)
          }
          onRunCommand={handleRunCommand}
          onClearWidget={(id) => void clearBurst(id)}
          onOpenPresets={() => setPresetModalOpen(true)}
        />
      </div>

      <StreamDrawer
        open={state.streamDrawerOpen}
        streams={state.streams}
        activeStreamId={state.activeStreamId}
        onToggleOpen={() =>
          hubActions.setStreamDrawerOpen(!state.streamDrawerOpen)
        }
        onSelectStream={(id) => hubActions.setActiveStreamId(id)}
        onCancelStream={(id) => void cancelStream(id)}
      />

      <PresetModal
        open={presetModalOpen}
        presets={state.config.presets}
        onClose={() => setPresetModalOpen(false)}
        onApplyPreset={(id) => {
          void applyBurstPreset(id);
          setPresetModalOpen(false);
        }}
        onDeletePreset={(id) => void deleteBurstPreset(id)}
      />

      <DestructiveConfirmModal
        pendingRequest={pendingDestructive}
        onCancel={() => setPendingDestructive(null)}
        onConfirm={(req) => {
          setPendingDestructive(null);
          void runBurstCommand(req);
        }}
      />
    </div>
  );
}

export default App;

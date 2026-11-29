import { useEffect, useSyncExternalStore } from "react";
import { getFile, getSnapshot, subscribeEvents } from "../lib/api";
import type {
  AgentSession,
  BranchGraph,
  BurstWidget,
  CodeLocation,
  FilePayload,
  HubEvent,
  HubStateSnapshot,
  LineDiff,
  PineburstConfig,
  PulseCursor,
  StreamRun,
} from "../types/pineburst";

export type CenterMode = "code" | "branch" | "split";
export type HubFollowMode = "follow" | "pin";

export interface HubStoreState {
  connected: boolean;
  error: string | null;
  workspaceRoot: string;
  hubPort: number;
  agents: AgentSession[];
  selectedAgentId: string | null;
  followMode: HubFollowMode;
  centerMode: CenterMode;
  history: CodeLocation[];
  activeLocation: CodeLocation | null;
  activeFile: FilePayload | null;
  pulses: PulseCursor[];
  diffs: Record<string, LineDiff[]>;
  activeBranch: BranchGraph | null;
  widgets: BurstWidget[];
  streams: StreamRun[];
  activeStreamId: string | null;
  streamDrawerOpen: boolean;
  burstCollapsed: boolean;
  config: PineburstConfig;
}

const initialState: HubStoreState = {
  connected: false,
  error: null,
  workspaceRoot: "",
  hubPort: 47831,
  agents: [],
  selectedAgentId: null,
  followMode: "follow",
  centerMode: "code",
  history: [],
  activeLocation: null,
  activeFile: null,
  pulses: [],
  diffs: {},
  activeBranch: null,
  widgets: [],
  streams: [],
  activeStreamId: null,
  streamDrawerOpen: false,
  burstCollapsed: false,
  config: {
    presets: [],
    lsp: {},
    hooks: { enabled: true, auto_follow: true, destructive_patterns: [] },
  },
};

let storeState: HubStoreState = initialState;
const listeners = new Set<() => void>();

function setStore(updater: (prev: HubStoreState) => HubStoreState): void {
  storeState = updater(storeState);
  listeners.forEach((l) => l());
}

function applySnapshot(snap: HubStateSnapshot): void {
  setStore((prev) => ({
    ...prev,
    connected: true,
    error: null,
    workspaceRoot: snap.workspace_root,
    hubPort: snap.hub_port,
    agents: snap.agents,
    history: snap.history,
    activeLocation: snap.active_location,
    pulses: snap.pulses,
    diffs: snap.diffs,
    activeBranch: snap.active_branch,
    widgets: snap.widgets,
    streams: snap.streams,
    activeStreamId: prev.activeStreamId ?? snap.streams[0]?.run_id ?? null,
    config: snap.config,
  }));
}

async function loadActiveFile(path: string): Promise<void> {
  try {
    const file = await getFile(path);
    setStore((prev) => ({ ...prev, activeFile: file }));
  } catch {
    // file may be unavailable or outside workspace
  }
}

function applyEvent(event: HubEvent): void {
  switch (event.type) {
    case "agent_updated":
      setStore((prev) => {
        const idx = prev.agents.findIndex((a) => a.id === event.payload.id);
        const agents =
          idx >= 0
            ? prev.agents.map((a, i) => (i === idx ? event.payload : a))
            : [event.payload, ...prev.agents];
        return { ...prev, agents };
      });
      break;
    case "location_opened":
      setStore((prev) => {
        const shouldFollow =
          prev.followMode === "follow" &&
          (prev.selectedAgentId === null ||
            prev.selectedAgentId === event.payload.location.agent_id);
        return {
          ...prev,
          history: [event.payload.location, ...prev.history].slice(0, 200),
          activeLocation: shouldFollow
            ? event.payload.location
            : prev.activeLocation,
        };
      });
      void loadActiveFile(event.payload.location.path);
      break;
    case "pulse_updated":
      setStore((prev) => {
        const idx = prev.pulses.findIndex(
          (p) => p.agent_id === event.payload.agent_id,
        );
        const pulses =
          idx >= 0
            ? prev.pulses.map((p, i) => (i === idx ? event.payload : p))
            : [event.payload, ...prev.pulses];
        return { ...prev, pulses };
      });
      break;
    case "file_diff_updated":
      setStore((prev) => ({
        ...prev,
        diffs: { ...prev.diffs, [event.payload.path]: event.payload.diffs },
        activeFile:
          prev.activeFile && prev.activeFile.path === event.payload.path
            ? { ...prev.activeFile, diffs: event.payload.diffs }
            : prev.activeFile,
      }));
      break;
    case "branch_updated":
      setStore((prev) => ({ ...prev, activeBranch: event.payload }));
      break;
    case "burst_updated":
      setStore((prev) => {
        const idx = prev.widgets.findIndex(
          (w) => w.widget_id === event.payload.widget_id,
        );
        const widgets =
          idx >= 0
            ? prev.widgets.map((w, i) => (i === idx ? event.payload : w))
            : [event.payload, ...prev.widgets];
        return { ...prev, widgets, burstCollapsed: false };
      });
      break;
    case "burst_removed":
      setStore((prev) => ({
        ...prev,
        widgets: prev.widgets.filter(
          (w) => w.widget_id !== event.payload.widget_id,
        ),
      }));
      break;
    case "stream_started":
      setStore((prev) => ({
        ...prev,
        streams: [event.payload, ...prev.streams],
        activeStreamId: event.payload.run_id,
        streamDrawerOpen: true,
      }));
      break;
    case "stream_chunk":
      setStore((prev) => ({
        ...prev,
        streams: prev.streams.map((s) =>
          s.run_id === event.payload.run_id
            ? { ...s, chunks: [...s.chunks, event.payload] }
            : s,
        ),
      }));
      break;
    case "stream_finished":
      setStore((prev) => ({
        ...prev,
        streams: prev.streams.map((s) =>
          s.run_id === event.payload.run_id
            ? {
                ...s,
                status: event.payload.status,
                exit_code: event.payload.exit_code,
                finished_at: event.payload.finished_at,
              }
            : s,
        ),
      }));
      break;
    case "config_updated":
      setStore((prev) => ({ ...prev, config: event.payload }));
      break;
  }
}

export const hubActions = {
  setSelectedAgentId(agentId: string | null) {
    setStore((prev) => ({ ...prev, selectedAgentId: agentId }));
  },
  setFollowMode(followMode: HubFollowMode) {
    setStore((prev) => ({ ...prev, followMode }));
  },
  setCenterMode(centerMode: CenterMode) {
    setStore((prev) => ({ ...prev, centerMode }));
  },
  setActiveStreamId(runId: string | null) {
    setStore((prev) => ({ ...prev, activeStreamId: runId }));
  },
  setStreamDrawerOpen(open: boolean) {
    setStore((prev) => ({ ...prev, streamDrawerOpen: open }));
  },
  setBurstCollapsed(collapsed: boolean) {
    setStore((prev) => ({ ...prev, burstCollapsed: collapsed }));
  },
  selectLocation(location: CodeLocation) {
    setStore((prev) => ({ ...prev, activeLocation: location }));
    void loadActiveFile(location.path);
  },
};

export function useHubStore(): HubStoreState {
  const state = useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => storeState,
  );

  useEffect(() => {
    let active = true;
    void getSnapshot()
      .then((snap) => {
        if (!active) return;
        applySnapshot(snap);
        if (snap.active_location) {
          void loadActiveFile(snap.active_location.path);
        }
      })
      .catch((err: unknown) => {
        if (!active) return;
        setStore((prev) => ({
          ...prev,
          error: err instanceof Error ? err.message : String(err),
        }));
      });

    const unsubscribe = subscribeEvents((ev) => {
      if (active) {
        applyEvent(ev);
      }
    });

    return () => {
      active = false;
      unsubscribe();
    };
  }, []);

  return state;
}

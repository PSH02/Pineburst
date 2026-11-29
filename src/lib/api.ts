import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  BranchGraph,
  BurstWidget,
  CodeLocation,
  FilePayload,
  HubEvent,
  HubStateSnapshot,
  PineburstConfig,
  RunCommandRequest,
  StreamRun,
} from "../types/pineburst";

const DEFAULT_HUB_PORT = "47831";

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function getHubPort(): string {
  if (typeof window !== "undefined") {
    const queryPort = new URLSearchParams(window.location.search).get(
      "hubPort",
    );
    if (queryPort && /^\d+$/.test(queryPort)) {
      return queryPort;
    }
  }
  const envPort = import.meta.env.VITE_PINEBURST_PORT as string | undefined;
  if (envPort && /^\d+$/.test(envPort)) {
    return envPort;
  }
  return DEFAULT_HUB_PORT;
}

export function getHubBaseUrl(): string {
  return `http://127.0.0.1:${getHubPort()}`;
}

async function httpRequest<T>(
  path: string,
  init?: RequestInit,
): Promise<T> {
  const res = await fetch(`${getHubBaseUrl()}${path}`, {
    ...init,
    headers: {
      "Content-Type": "application/json",
      ...(init?.headers ?? {}),
    },
  });
  if (!res.ok) {
    const text = await res.text().catch(() => res.statusText);
    throw new Error(`HTTP ${res.status}: ${text}`);
  }
  if (res.status === 204) {
    return undefined as T;
  }
  return (await res.json()) as T;
}

export async function getSnapshot(): Promise<HubStateSnapshot> {
  if (isTauri()) {
    return invoke<HubStateSnapshot>("get_snapshot");
  }
  return httpRequest<HubStateSnapshot>("/api/snapshot");
}

export async function getFile(path: string): Promise<FilePayload> {
  if (isTauri()) {
    return invoke<FilePayload>("read_file_payload", { path });
  }
  return httpRequest<FilePayload>(
    `/api/file?path=${encodeURIComponent(path)}`,
  );
}

export async function openLocation(params: {
  path: string;
  start_line: number;
  end_line: number;
  title?: string;
  note?: string;
  focus?: boolean;
  agent_id?: string;
}): Promise<CodeLocation> {
  if (isTauri()) {
    return invoke<CodeLocation>("open_location", params);
  }
  return httpRequest<CodeLocation>("/api/open", {
    method: "POST",
    body: JSON.stringify(params),
  });
}

export async function queryBranch(params: {
  path: string;
  symbol_name: string;
  depth?: number;
}): Promise<BranchGraph> {
  if (isTauri()) {
    return invoke<BranchGraph>("query_branch", params);
  }
  return httpRequest<BranchGraph>("/api/branch", {
    method: "POST",
    body: JSON.stringify(params),
  });
}

export async function runBurstCommand(
  req: RunCommandRequest,
): Promise<StreamRun> {
  if (isTauri()) {
    return invoke<StreamRun>("run_burst_command", { req });
  }
  return httpRequest<StreamRun>("/api/run", {
    method: "POST",
    body: JSON.stringify(req),
  });
}

export async function cancelStream(runId: string): Promise<void> {
  if (isTauri()) {
    await invoke<void>("cancel_stream", { runId });
    return;
  }
  await httpRequest<void>(`/api/stream/${encodeURIComponent(runId)}/cancel`, {
    method: "POST",
  });
}

export async function clearBurst(widgetId: string): Promise<void> {
  if (isTauri()) {
    await invoke<void>("clear_burst_widget", { widgetId });
    return;
  }
  await httpRequest<void>(`/api/burst/${encodeURIComponent(widgetId)}`, {
    method: "DELETE",
  });
}

export async function saveBurstPreset(
  widget: BurstWidget,
  name?: string,
): Promise<PineburstConfig> {
  if (isTauri()) {
    return invoke<PineburstConfig>("save_burst_preset", { widget, name });
  }
  return httpRequest<PineburstConfig>("/api/presets", {
    method: "POST",
    body: JSON.stringify({ widget, name }),
  });
}

export async function applyBurstPreset(presetId: string): Promise<BurstWidget> {
  if (isTauri()) {
    return invoke<BurstWidget>("apply_burst_preset", { presetId });
  }
  return httpRequest<BurstWidget>(
    `/api/presets/${encodeURIComponent(presetId)}/apply`,
    { method: "POST" },
  );
}

export async function deleteBurstPreset(
  presetId: string,
): Promise<PineburstConfig> {
  if (isTauri()) {
    return invoke<PineburstConfig>("delete_burst_preset", { presetId });
  }
  return httpRequest<PineburstConfig>(
    `/api/presets/${encodeURIComponent(presetId)}`,
    { method: "DELETE" },
  );
}

export async function updateConfig(
  config: PineburstConfig,
): Promise<PineburstConfig> {
  if (isTauri()) {
    return invoke<PineburstConfig>("update_config", { config });
  }
  return httpRequest<PineburstConfig>("/api/config", {
    method: "PUT",
    body: JSON.stringify(config),
  });
}

export function subscribeEvents(onEvent: (event: HubEvent) => void): () => void {
  if (isTauri()) {
    let active = true;
    let unlisten: UnlistenFn | null = null;
    void listen<HubEvent>("pineburst:event", (msg) => {
      if (active) {
        onEvent(msg.payload);
      }
    }).then((fn) => {
      if (!active) {
        fn();
      } else {
        unlisten = fn;
      }
    });
    return () => {
      active = false;
      if (unlisten) {
        unlisten();
      }
    };
  }

  const es = new EventSource(`${getHubBaseUrl()}/api/events`);
  es.onmessage = (msg) => {
    try {
      const parsed = JSON.parse(msg.data) as HubEvent;
      onEvent(parsed);
    } catch {
      // ignore malformed keepalive/event payloads
    }
  };
  return () => {
    es.close();
  };
}

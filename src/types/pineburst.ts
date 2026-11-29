export type AgentStatus = "reading" | "editing" | "idle";

export interface AgentSession {
  id: string;
  name: string;
  color: string;
  cwd: string | null;
  client_name: string | null;
  status: AgentStatus;
  last_seen: string;
  active_file: string | null;
  active_line: number | null;
}

export interface CodeLocation {
  path: string;
  start_line: number;
  end_line: number;
  title: string | null;
  note: string | null;
  agent_id: string;
  agent_name: string;
  agent_color: string;
  opened_at: string;
}

export type PulseAction = "read" | "edit";

export interface PulseCursor {
  agent_id: string;
  agent_name: string;
  agent_color: string;
  action: PulseAction;
  path: string;
  start_line: number;
  end_line: number;
  updated_at: string;
}

export type LineDiffKind = "added" | "modified" | "deleted";

export interface LineDiff {
  line: number;
  kind: LineDiffKind;
  old_text: string | null;
}

export interface InlineNote {
  id: string;
  path: string;
  start_line: number;
  end_line: number;
  title: string | null;
  note: string;
  agent_id: string;
  agent_name: string;
  agent_color: string;
  created_at: string;
}

export interface FilePayload {
  path: string;
  content: string;
  language: string;
  diffs: LineDiff[];
  notes: InlineNote[];
  pulses: PulseCursor[];
}

export interface BranchNode {
  id: string;
  label: string;
  kind: string;
  path: string;
  start_line: number;
  end_line: number;
  is_root: boolean;
}

export interface BranchEdge {
  id: string;
  source: string;
  target: string;
  relation: string;
}

export interface BranchGraph {
  root_symbol: string;
  path: string;
  depth: number;
  source: string;
  nodes: BranchNode[];
  edges: BranchEdge[];
}

export type BurstScope = "agent" | "global";

export type BurstComponent =
  | {
      type: "button";
      id: string;
      label: string;
      command: string;
      destructive?: boolean;
      variant?: string | null;
      cwd?: string | null;
    }
  | {
      type: "checkbox";
      id: string;
      label: string;
      default_value?: boolean;
      description?: string | null;
    }
  | {
      type: "input";
      id: string;
      label: string;
      placeholder?: string | null;
      default_value?: string | null;
    }
  | {
      type: "select";
      id: string;
      label: string;
      options: string[];
      default_value?: string | null;
    }
  | {
      type: "text";
      id: string;
      content: string;
      variant?: string | null;
    }
  | {
      type: "badge";
      id: string;
      label: string;
      variant?: string | null;
    }
  | {
      type: "divider";
      id?: string | null;
      label?: string | null;
    }
  | {
      type: "ui_resource";
      id: string;
      uri: string;
      html?: string | null;
      height?: number | null;
    };

export interface BurstWidget {
  widget_id: string;
  scope: BurstScope;
  agent_id: string | null;
  agent_name: string | null;
  title: string;
  components: BurstComponent[];
  ui_uri: string | null;
  ui_html: string | null;
  updated_at: string;
}

export type StreamStatus = "running" | "success" | "failed" | "cancelled";

export type StreamSource = "stdout" | "stderr" | "system";

export interface StreamChunk {
  run_id: string;
  stream: StreamSource;
  line: string;
  timestamp: string;
}

export interface StreamRun {
  run_id: string;
  widget_id: string | null;
  label: string;
  command: string;
  cwd: string | null;
  status: StreamStatus;
  exit_code: number | null;
  started_at: string;
  finished_at: string | null;
  chunks: StreamChunk[];
}

export interface BurstPreset {
  id: string;
  name: string;
  description?: string | null;
  scope: BurstScope;
  title: string;
  components: BurstComponent[];
  ui_uri?: string | null;
  ui_html?: string | null;
}

export interface LspServerConfig {
  command: string;
  args: string[];
}

export interface HooksConfig {
  enabled: boolean;
  auto_follow: boolean;
  destructive_patterns: string[];
}

export interface PineburstConfig {
  presets: BurstPreset[];
  lsp: Record<string, LspServerConfig>;
  hooks: HooksConfig;
}

export interface PulseRequest {
  agent_id: string;
  agent_name?: string | null;
  cwd?: string | null;
  action: PulseAction;
  path: string;
  start_line: number;
  end_line?: number | null;
}

export interface RunCommandRequest {
  widget_id?: string | null;
  label?: string | null;
  command: string;
  cwd?: string | null;
  inputs?: Record<string, unknown> | null;
  destructive?: boolean | null;
  confirmed?: boolean | null;
}

export interface HubStateSnapshot {
  workspace_root: string;
  hub_port: number;
  agents: AgentSession[];
  history: CodeLocation[];
  active_location: CodeLocation | null;
  pulses: PulseCursor[];
  notes: Record<string, InlineNote[]>;
  diffs: Record<string, LineDiff[]>;
  active_branch: BranchGraph | null;
  widgets: BurstWidget[];
  streams: StreamRun[];
  config: PineburstConfig;
}

export type HubEvent =
  | { type: "agent_updated"; payload: AgentSession }
  | {
      type: "location_opened";
      payload: { location: CodeLocation; focus: boolean };
    }
  | { type: "pulse_updated"; payload: PulseCursor }
  | {
      type: "file_diff_updated";
      payload: { path: string; diffs: LineDiff[] };
    }
  | { type: "branch_updated"; payload: BranchGraph }
  | { type: "burst_updated"; payload: BurstWidget }
  | { type: "burst_removed"; payload: { widget_id: string } }
  | { type: "stream_started"; payload: StreamRun }
  | { type: "stream_chunk"; payload: StreamChunk }
  | {
      type: "stream_finished";
      payload: {
        run_id: string;
        status: StreamStatus;
        exit_code: number | null;
        finished_at: string;
      };
    }
  | { type: "config_updated"; payload: PineburstConfig };

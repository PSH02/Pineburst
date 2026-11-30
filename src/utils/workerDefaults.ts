import type {
  DetectedCliAgent,
  DetectedLocalServer,
  WorkerConfig,
  WorkerTier,
} from "../types/pineburst";
const CLI_DEFAULT_ARGS: Record<
  string,
  { args: string[]; tier: WorkerTier; fruit: string }
> = {
  claude: { args: ["-p", "{{prompt}}"], tier: "heavy", fruit: "pineapple" },
  codex: { args: ["exec", "{{prompt}}"], tier: "standard", fruit: "orange" },
  opencode: { args: ["run", "{{prompt}}"], tier: "standard", fruit: "lime" },
  cursor: {
    args: ["--print", "{{prompt}}"],
    tier: "standard",
    fruit: "blueberry",
  },
  aider: {
    args: ["--message", "{{prompt}}", "--yes-always"],
    tier: "fast",
    fruit: "grape",
  },
};

export function isLikelyStandbyPath(path: string): boolean {
  const normalized = path.replace(/\\/g, "/").replace(/\/+$/, "");
  return (
    normalized.endsWith("/.pineburst/standby") ||
    normalized.endsWith("/pineburst-standby")
  );
}

function normalizeOpenAiBaseUrl(endpoint: string): string {
  const trimmed = endpoint.replace(/\/+$/, "");
  return trimmed.endsWith("/v1") ? trimmed : `${trimmed}/v1`;
}

export function buildCliWorkerConfig(
  agent: DetectedCliAgent,
  verifyCmd: string | null,
): WorkerConfig {
  const preset = CLI_DEFAULT_ARGS[agent.id] ?? {
    args: ["{{prompt}}"],
    tier: "standard" as WorkerTier,
    fruit: "orange",
  };
  return {
    id: agent.id,
    display_name: agent.display_name,
    role: `${agent.display_name} CLI Worker`,
    fruit_icon: preset.fruit,
    enabled: true,
    auto_worktree: true,
    tier: preset.tier,
    verify_cmd: verifyCmd,
    max_verify_retries: 1,
    max_diff_lines: 400,
    runner: {
      type: "cli",
      command: agent.command,
      args: preset.args,
      cwd: null,
    },
  };
}

export function buildLocalServerWorkerConfig(
  server: DetectedLocalServer,
  model: string,
  verifyCmd: string | null,
): WorkerConfig {
  return {
    id: server.id,
    display_name: `${server.display_name} (${model})`,
    role: `Local LLM (${server.display_name})`,
    fruit_icon: server.id === "ollama" ? "mango" : "kiwi",
    enabled: true,
    auto_worktree: false,
    tier: "fast",
    verify_cmd: verifyCmd,
    max_verify_retries: 0,
    max_diff_lines: 300,
    runner: {
      type: "openai_compatible",
      base_url: normalizeOpenAiBaseUrl(server.endpoint),
      model,
      api_key_env: null,
      system_prompt: null,
    },
  };
}

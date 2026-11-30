import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  Bot,
  Check,
  FolderGit2,
  FolderOpen,
  Loader2,
  Plus,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  Swords,
  Terminal,
  Upload,
} from "lucide-react";
import { useTranslation } from "../i18n";
import { detectEnvironment, isTauri } from "../lib/api";
import { hubActions } from "../store/useHubStore";
import type {
  BurstPreset,
  DetectedCliAgent,
  DetectedLocalServer,
  EnvironmentDetectResult,
  PineburstConfig,
  ProjectView,
  WorkerConfig,
  WorkerTier,
} from "../types/pineburst";
import { PineappleMascot } from "./FruitIcons";

export interface OnboardingCardProps {
  workspaceRoot: string;
  config: PineburstConfig;
  projects?: ProjectView[];
  onUpdateConfig: (nextConfig: PineburstConfig) => Promise<unknown>;
  onSwitchWorkspace: (workspaceRoot: string) => Promise<unknown>;
  onOpenWorkerSettings?: () => void;
}

const CLI_DEFAULT_ARGS: Record<string, { args: string[]; tier: WorkerTier; fruit: string }> = {
  claude: { args: ["-p", "{{prompt}}"], tier: "heavy", fruit: "pineapple" },
  codex: { args: ["exec", "{{prompt}}"], tier: "standard", fruit: "orange" },
  opencode: { args: ["run", "{{prompt}}"], tier: "standard", fruit: "lime" },
  cursor: { args: ["--print", "{{prompt}}"], tier: "standard", fruit: "blueberry" },
  aider: { args: ["--message", "{{prompt}}", "--yes-always"], tier: "fast", fruit: "grape" },
};

function isLikelyStandbyPath(path: string): boolean {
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

function buildCliWorkerConfig(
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

function buildLocalServerWorkerConfig(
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

export function OnboardingCard({
  workspaceRoot,
  config,
  projects = [],
  onUpdateConfig,
  onSwitchWorkspace,
  onOpenWorkerSettings,
}: OnboardingCardProps) {
  const { t } = useTranslation();
  const [detecting, setDetecting] = useState(true);
  const [detectError, setDetectError] = useState<string | null>(null);
  const [detection, setDetection] = useState<EnvironmentDetectResult | null>(
    null,
  );
  const [selectedAgents, setSelectedAgents] = useState<Record<string, boolean>>(
    {},
  );
  const [selectedServers, setSelectedServers] = useState<
    Record<string, boolean>
  >({});
  const [selectedModels, setSelectedModels] = useState<Record<string, string>>(
    {},
  );
  const [enableVerifyCmd, setEnableVerifyCmd] = useState(true);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);

  // Standby workspace state
  const [repoInputOpen, setRepoInputOpen] = useState(false);
  const [repoPathInput, setRepoPathInput] = useState("");
  const [switchingRepo, setSwitchingRepo] = useState(false);
  const [switchError, setSwitchError] = useState<string | null>(null);
  const [dragActive, setDragActive] = useState(false);
  const repoInputRef = useRef<HTMLInputElement | null>(null);

  const runDetection = useCallback(async () => {
    setDetecting(true);
    setDetectError(null);
    try {
      const res = await detectEnvironment();
      setDetection(res);
      const nextAgents: Record<string, boolean> = {};
      for (const ag of res.cli_agents) {
        nextAgents[ag.id] = true;
      }
      setSelectedAgents(nextAgents);

      const nextServers: Record<string, boolean> = {};
      const nextModels: Record<string, string> = {};
      for (const srv of res.local_servers) {
        nextServers[srv.id] = srv.models.length > 0;
        if (srv.models.length > 0) {
          nextModels[srv.id] = srv.models[0];
        }
      }
      setSelectedServers(nextServers);
      setSelectedModels(nextModels);
      setEnableVerifyCmd(Boolean(res.suggested_verify_cmd));
    } catch (err: unknown) {
      setDetectError(err instanceof Error ? err.message : String(err));
    } finally {
      setDetecting(false);
    }
  }, []);

  useEffect(() => {
    void runDetection();
  }, [workspaceRoot, runDetection]);

  const isStandby =
    detection?.is_standby_workspace ?? isLikelyStandbyPath(workspaceRoot);

  const handleOpenRepo = useCallback(
    async (targetPath: string) => {
      const trimmed = targetPath.trim();
      if (!trimmed || switchingRepo) return;
      setSwitchingRepo(true);
      setSwitchError(null);
      try {
        await onSwitchWorkspace(trimmed);
      } catch (err: unknown) {
        setSwitchError(err instanceof Error ? err.message : String(err));
      } finally {
        setSwitchingRepo(false);
      }
    },
    [onSwitchWorkspace, switchingRepo],
  );

  useEffect(() => {
    if (!isStandby || !isTauri()) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    void getCurrentWebview()
      .onDragDropEvent((event) => {
        if (!active) return;
        if (event.payload.type === "enter" || event.payload.type === "over") {
          setDragActive(true);
        } else if (event.payload.type === "leave") {
          setDragActive(false);
        } else if (event.payload.type === "drop") {
          setDragActive(false);
          const droppedPath = event.payload.paths[0];
          if (droppedPath) {
            void handleOpenRepo(droppedPath);
          }
        }
      })
      .then((fn) => {
        if (!active) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch(() => {
        // ignore if webview drag-drop unavailable
      });

    return () => {
      active = false;
      if (unlisten) {
        unlisten();
      }
    };
  }, [isStandby, handleOpenRepo]);

  const recentNonStandbyProjects = useMemo(
    () =>
      projects.filter(
        (p) => !p.hidden && !p.is_active && !isLikelyStandbyPath(p.root_path),
      ),
    [projects],
  );

  const handleEnableSelected = async () => {
    if (!detection || saving) return;
    setSaving(true);
    setSaveError(null);
    try {
      const verifyCmd =
        enableVerifyCmd && detection.suggested_verify_cmd
          ? detection.suggested_verify_cmd.command
          : null;

      const workers: WorkerConfig[] = [];
      for (const ag of detection.cli_agents) {
        if (selectedAgents[ag.id]) {
          workers.push(buildCliWorkerConfig(ag, verifyCmd));
        }
      }
      for (const srv of detection.local_servers) {
        if (selectedServers[srv.id]) {
          const model =
            selectedModels[srv.id] ?? srv.models[0] ?? "qwen2.5-coder";
          workers.push(buildLocalServerWorkerConfig(srv, model, verifyCmd));
        }
      }

      const presets: BurstPreset[] = [...(config.presets ?? [])];
      if (verifyCmd && !presets.some((p) => p.id === "verify-gate")) {
        presets.push({
          id: "verify-gate",
          name: t("onboarding.defaultVerifyPresetName"),
          description:
            detection.suggested_verify_cmd?.reason ??
            t("onboarding.defaultVerifyPresetDesc"),
          scope: "global",
          title: t("onboarding.defaultVerifyPresetName"),
          kind: "lever",
          components: [
            {
              type: "button",
              id: "run-verify",
              label: verifyCmd,
              command: verifyCmd,
              destructive: false,
              variant: "primary",
            },
          ],
        });
      }

      const nextConfig: PineburstConfig = {
        ...config,
        presets,
        worker_pool: {
          enabled: true,
          default_verify_cmd: verifyCmd,
          workers,
        },
      };

      await onUpdateConfig(nextConfig);
    } catch (err: unknown) {
      setSaveError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  const selectedCount =
    (detection?.cli_agents.filter((a) => selectedAgents[a.id]).length ?? 0) +
    (detection?.local_servers.filter((s) => selectedServers[s.id]).length ??
      0) +
    (enableVerifyCmd && detection?.suggested_verify_cmd ? 1 : 0);

  if (isStandby) {
    return (
      <div className="flex h-full flex-col items-center justify-center overflow-y-auto bg-[var(--pb-bg)] px-6 py-8">
        <div className="w-full max-w-lg space-y-5 text-center">
          <div className="mx-auto flex h-12 w-12 items-center justify-center rounded-2xl border border-[var(--pb-border)] bg-[var(--pb-surface)] shadow-[var(--pb-shadow-sm)]">
            <PineappleMascot expression="standby" size={32} />
          </div>

          <div className="space-y-1.5">
            <h2 className="text-base font-semibold tracking-tight text-[var(--pb-text)]">
              {t("onboarding.standbyTitle")}
            </h2>
            <p className="text-xs leading-relaxed text-[var(--pb-text-muted)]">
              {t("onboarding.standbySubtitle")}
            </p>
          </div>

          {/* Drag-and-drop & Open Git Repository Area */}
          <div
            onDragOver={(e) => {
              e.preventDefault();
              setDragActive(true);
            }}
            onDragLeave={() => setDragActive(false)}
            onDrop={(e) => {
              e.preventDefault();
              setDragActive(false);
              const textPath = e.dataTransfer.getData("text/plain")?.trim();
              if (textPath) {
                void handleOpenRepo(textPath);
              } else {
                setRepoInputOpen(true);
                setTimeout(() => repoInputRef.current?.focus(), 0);
              }
            }}
            className={`rounded-2xl border-2 border-dashed p-6 transition-colors ${
              dragActive
                ? "border-[var(--pb-accent)] bg-[var(--pb-accent-soft)]"
                : "border-[var(--pb-border-strong)] bg-[var(--pb-surface)]"
            }`}
          >
            <div className="flex flex-col items-center gap-3">
              <div className="flex h-10 w-10 items-center justify-center rounded-xl bg-[var(--pb-subtle)] text-[var(--pb-accent)]">
                {switchingRepo ? (
                  <Loader2 className="h-5 w-5 animate-spin" />
                ) : (
                  <Upload className="h-5 w-5" />
                )}
              </div>
              <div className="space-y-1">
                <p className="text-xs font-medium text-[var(--pb-text)]">
                  {t("onboarding.dropZoneTitle")}
                </p>
                <p className="text-[11px] text-[var(--pb-text-faint)]">
                  {t("onboarding.dropZoneHint")}
                </p>
              </div>

              <button
                type="button"
                disabled={switchingRepo}
                onClick={() => {
                  setRepoInputOpen(true);
                  setTimeout(() => repoInputRef.current?.focus(), 0);
                }}
                className="inline-flex items-center gap-2 rounded-xl bg-[var(--pb-primary-bg)] px-4 py-2 text-xs font-semibold text-[var(--pb-primary-text)] shadow-[var(--pb-shadow-sm)] transition-all hover:bg-[var(--pb-primary-hover)] active:scale-95 disabled:opacity-50"
              >
                <FolderOpen className="h-4 w-4" />
                <span>{t("onboarding.openGitRepo")}</span>
              </button>

              {repoInputOpen && (
                <form
                  onSubmit={(e: FormEvent) => {
                    e.preventDefault();
                    void handleOpenRepo(repoPathInput);
                  }}
                  className="mt-2 flex w-full items-center gap-2"
                >
                  <input
                    ref={repoInputRef}
                    type="text"
                    value={repoPathInput}
                    onChange={(e) => setRepoPathInput(e.target.value)}
                    placeholder="/path/to/your/git-repo"
                    disabled={switchingRepo}
                    className="h-8 min-w-0 flex-1 rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-bg)] px-2.5 font-mono text-xs text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-accent)] focus:outline-none"
                  />
                  <button
                    type="submit"
                    disabled={!repoPathInput.trim() || switchingRepo}
                    className="inline-flex h-8 shrink-0 items-center gap-1 rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-3 text-xs font-medium text-[var(--pb-text)] transition-colors hover:bg-[var(--pb-hover)] disabled:opacity-45"
                  >
                    <span>{t("onboarding.openAction")}</span>
                  </button>
                </form>
              )}

              {switchError && (
                <p className="text-[11px] text-[var(--pb-danger)]">
                  {switchError}
                </p>
              )}
            </div>
          </div>

          {recentNonStandbyProjects.length > 0 && (
            <div className="space-y-1.5 text-left">
              <span className="block text-[10.5px] font-semibold uppercase tracking-[0.06em] text-[var(--pb-text-muted)]">
                {t("onboarding.recentRepos")}
              </span>
              <div className="space-y-1">
                {recentNonStandbyProjects.slice(0, 4).map((proj) => (
                  <button
                    key={proj.id}
                    type="button"
                    disabled={switchingRepo}
                    onClick={() => void handleOpenRepo(proj.root_path)}
                    className="flex w-full items-center justify-between gap-2 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] px-3 py-2 text-left transition-colors hover:bg-[var(--pb-hover)]"
                  >
                    <span className="flex min-w-0 items-center gap-2">
                      <FolderGit2 className="h-3.5 w-3.5 shrink-0 text-[var(--pb-accent)]" />
                      <span className="truncate text-xs font-medium text-[var(--pb-text)]">
                        {proj.name}
                      </span>
                    </span>
                    <span className="truncate font-mono text-[10.5px] text-[var(--pb-text-faint)]">
                      {proj.root_path}
                    </span>
                  </button>
                ))}
              </div>
            </div>
          )}
        </div>
      </div>
    );
  }

  return (
    <div className="flex h-full flex-col items-center justify-center overflow-y-auto bg-[var(--pb-bg)] px-6 py-8">
      <div className="w-full max-w-xl space-y-4">
        <div className="flex flex-col items-center text-center">
          <div className="mb-3 flex h-12 w-12 items-center justify-center rounded-2xl border border-[var(--pb-border)] bg-[var(--pb-surface)] shadow-[var(--pb-shadow-sm)]">
            <PineappleMascot expression="standby" size={30} />
          </div>
          <h2 className="text-sm font-semibold tracking-tight text-[var(--pb-text)]">
            {t("onboarding.title")}
          </h2>
          <p className="mt-1 max-w-md text-xs leading-relaxed text-[var(--pb-text-muted)]">
            {t("onboarding.subtitle")}
          </p>
        </div>

        <div className="space-y-3 rounded-2xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-4 shadow-[var(--pb-shadow-sm)]">
          <div className="flex items-center justify-between gap-2">
            <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-[var(--pb-text)]">
              <Sparkles className="h-3.5 w-3.5 text-[var(--pb-accent)]" />
              <span>{t("onboarding.detectedTitle")}</span>
            </span>
            <button
              type="button"
              disabled={detecting}
              onClick={() => void runDetection()}
              className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-elevated)] px-2 py-1 text-[11px] font-medium text-[var(--pb-text-muted)] transition-colors hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] disabled:opacity-50"
            >
              <RefreshCw
                className={`h-3 w-3 ${detecting ? "animate-spin" : ""}`}
              />
              <span>{t("common.refresh")}</span>
            </button>
          </div>

          {detecting ? (
            <div className="flex items-center justify-center gap-2 py-6 text-xs text-[var(--pb-text-muted)]">
              <Loader2 className="h-4 w-4 animate-spin text-[var(--pb-accent)]" />
              <span>{t("onboarding.scanning")}</span>
            </div>
          ) : detectError ? (
            <div className="rounded-xl border border-[var(--pb-danger)]/35 bg-[var(--pb-danger-soft)] p-3 text-xs text-[var(--pb-danger)]">
              {detectError}
            </div>
          ) : detection ? (
            <div className="space-y-2.5">
              {/* Detected CLI Agents */}
              {detection.cli_agents.map((ag) => {
                const checked = Boolean(selectedAgents[ag.id]);
                return (
                  <label
                    key={ag.id}
                    className={`flex cursor-pointer items-center justify-between gap-3 rounded-xl border p-3 transition-colors ${
                      checked
                        ? "border-[var(--pb-accent)]/40 bg-[var(--pb-accent-soft)]/35"
                        : "border-[var(--pb-border)] bg-[var(--pb-elevated)]/60 hover:bg-[var(--pb-hover)]"
                    }`}
                  >
                    <div className="flex min-w-0 items-center gap-2.5">
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={(e) =>
                          setSelectedAgents((prev) => ({
                            ...prev,
                            [ag.id]: e.target.checked,
                          }))
                        }
                        className="h-4 w-4 accent-[var(--pb-accent)]"
                      />
                      <Terminal className="h-4 w-4 shrink-0 text-[var(--pb-accent)]" />
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span className="text-xs font-semibold text-[var(--pb-text)]">
                            {ag.display_name}
                          </span>
                          <span className="rounded bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)]">
                            CLI
                          </span>
                        </div>
                        <p className="truncate font-mono text-[10.5px] text-[var(--pb-text-faint)]">
                          {ag.path}
                        </p>
                      </div>
                    </div>
                  </label>
                );
              })}

              {/* Detected Local LLM Servers */}
              {detection.local_servers.map((srv) => {
                const checked = Boolean(selectedServers[srv.id]);
                const activeModel =
                  selectedModels[srv.id] ?? srv.models[0] ?? "";
                return (
                  <div
                    key={srv.id}
                    className={`flex flex-wrap items-center justify-between gap-3 rounded-xl border p-3 transition-colors ${
                      checked
                        ? "border-[var(--pb-accent)]/40 bg-[var(--pb-accent-soft)]/35"
                        : "border-[var(--pb-border)] bg-[var(--pb-elevated)]/60 hover:bg-[var(--pb-hover)]"
                    }`}
                  >
                    <label className="flex min-w-0 flex-1 cursor-pointer items-center gap-2.5">
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={(e) =>
                          setSelectedServers((prev) => ({
                            ...prev,
                            [srv.id]: e.target.checked,
                          }))
                        }
                        className="h-4 w-4 accent-[var(--pb-accent)]"
                      />
                      <Bot className="h-4 w-4 shrink-0 text-[var(--pb-accent)]" />
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span className="text-xs font-semibold text-[var(--pb-text)]">
                            {srv.display_name}
                          </span>
                          <span className="rounded bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)]">
                            Local API
                          </span>
                        </div>
                        <p className="truncate font-mono text-[10.5px] text-[var(--pb-text-faint)]">
                          {srv.endpoint}
                        </p>
                      </div>
                    </label>

                    {srv.models.length > 0 && (
                      <select
                        value={activeModel}
                        onChange={(e) =>
                          setSelectedModels((prev) => ({
                            ...prev,
                            [srv.id]: e.target.value,
                          }))
                        }
                        aria-label={`${srv.display_name} model`}
                        className="h-7 max-w-[180px] rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2 font-mono text-[11px] text-[var(--pb-text)] focus:border-[var(--pb-accent)] focus:outline-none"
                      >
                        {srv.models.map((m) => (
                          <option key={m} value={m}>
                            {m}
                          </option>
                        ))}
                      </select>
                    )}
                  </div>
                );
              })}

              {/* Suggested Verify Command */}
              {detection.suggested_verify_cmd && (
                <label
                  className={`flex cursor-pointer items-center justify-between gap-3 rounded-xl border p-3 transition-colors ${
                    enableVerifyCmd
                      ? "border-[var(--pb-accent)]/40 bg-[var(--pb-accent-soft)]/35"
                      : "border-[var(--pb-border)] bg-[var(--pb-elevated)]/60 hover:bg-[var(--pb-hover)]"
                  }`}
                >
                  <div className="flex min-w-0 items-center gap-2.5">
                    <input
                      type="checkbox"
                      checked={enableVerifyCmd}
                      onChange={(e) => setEnableVerifyCmd(e.target.checked)}
                      className="h-4 w-4 accent-[var(--pb-accent)]"
                    />
                    <ShieldCheck className="h-4 w-4 shrink-0 text-[var(--pb-accent)]" />
                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5">
                        <span className="text-xs font-semibold text-[var(--pb-text)]">
                          {t("onboarding.suggestedVerifyLabel")}
                        </span>
                        <code className="rounded bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10.5px] text-[var(--pb-text)]">
                          {detection.suggested_verify_cmd.command}
                        </code>
                      </div>
                      <p className="text-[10.5px] text-[var(--pb-text-muted)]">
                        {detection.suggested_verify_cmd.reason}
                      </p>
                    </div>
                  </div>
                </label>
              )}

              {detection.cli_agents.length === 0 &&
                detection.local_servers.length === 0 &&
                !detection.suggested_verify_cmd && (
                  <p className="py-3 text-center text-xs text-[var(--pb-text-muted)]">
                    {t("onboarding.nothingDetected")}
                  </p>
                )}
            </div>
          ) : null}

          {saveError && (
            <p className="text-xs text-[var(--pb-danger)]">{saveError}</p>
          )}

          <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--pb-border)] pt-3">
            {onOpenWorkerSettings ? (
              <button
                type="button"
                onClick={onOpenWorkerSettings}
                className="inline-flex items-center gap-1.5 rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-3 py-1.5 text-xs font-medium text-[var(--pb-text-muted)] transition-colors hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
              >
                <Plus className="h-3.5 w-3.5" />
                <span>{t("hub.addWorker")}</span>
              </button>
            ) : (
              <span />
            )}

            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                disabled={saving || detecting || selectedCount === 0}
                onClick={() => void handleEnableSelected()}
                className="inline-flex items-center gap-1.5 rounded-xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-3.5 py-2 text-xs font-semibold text-[var(--pb-text)] transition-all hover:bg-[var(--pb-hover)] active:scale-95 disabled:cursor-not-allowed disabled:opacity-45"
              >
                {saving ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Check className="h-3.5 w-3.5" />
                )}
                <span>{t("onboarding.enableSelected")}</span>
              </button>

              <button
                type="button"
                disabled={saving || detecting || selectedCount === 0}
                onClick={async () => {
                  await handleEnableSelected();
                  try {
                    await hubActions.dispatchRace({
                      goal: "Inspect this repository, summarize key architecture risks, and propose a minimal verified improvement.",
                      run_adversarial: true,
                      wait_for_result: false,
                    });
                  } catch {
                    // user can inspect error in BurstPanel
                  }
                }}
                className="inline-flex items-center gap-1.5 rounded-xl bg-[var(--pb-primary-bg)] px-4 py-2 text-xs font-semibold text-[var(--pb-primary-text)] shadow-[var(--pb-shadow-sm)] transition-all hover:bg-[var(--pb-primary-hover)] active:scale-95 disabled:cursor-not-allowed disabled:opacity-45"
              >
                <Swords className="h-3.5 w-3.5" />
                <span>{t("onboarding.runTwoAgentBattle")}</span>
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

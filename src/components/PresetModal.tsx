import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Blocks,
  Check,
  CheckCircle2,
  Code2,
  Copy,
  Layers,
  Loader2,
  Play,
  Sparkles,
  Terminal,
  Trash2,
  Webhook,
  X,
} from "lucide-react";
import { useTranslation } from "../i18n";
import {
  getCliInstallStatus,
  getHubBaseUrl,
  getHubPort,
  installCliSymlink,
} from "../lib/api";
import type {
  BurstPreset,
  CliInstallStatus,
  PineburstConfig,
} from "../types/pineburst";

export interface PresetModalProps {
  open: boolean;
  presets: BurstPreset[];
  config: PineburstConfig;
  onClose: () => void;
  onApplyPreset: (presetId: string) => void;
  onDeletePreset: (presetId: string) => void;
  onUpdateConfig: (nextConfig: PineburstConfig) => Promise<unknown>;
  cliStatus?: CliInstallStatus | null;
  onCliStatusChange?: (status: CliInstallStatus) => void;
  hubPort?: number;
  workspaceRoot?: string;
}

type ModalTab = "presets" | "advanced" | "hooks";
type AdvancedModuleKey =
  | "librarian"
  | "architecture_guard"
  | "gatekeeper"
  | "proactive"
  | "orchestration"
  | "hooks";

interface CopyButtonProps {
  text: string;
  label?: string;
}

function CopyButton({ text, label }: CopyButtonProps) {
  const { t } = useTranslation();
  const [copied, setCopied] = useState(false);

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // Clipboard API may be unavailable in restricted contexts
    }
  };

  return (
    <button
      type="button"
      onClick={() => void handleCopy()}
      className="inline-flex items-center gap-1.5 rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2 py-1 text-[11px] font-medium text-[var(--pb-text-muted)] shadow-[var(--pb-shadow-sm)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
    >
      {copied ? (
        <>
          <Check className="h-3 w-3 text-[var(--pb-accent)]" />
          <span className="text-[var(--pb-accent)]">{t("common.ok")}</span>
        </>
      ) : (
        <>
          <Copy className="h-3 w-3" />
          <span>{label ?? t("copy.rawCopy")}</span>
        </>
      )}
    </button>
  );
}

export function PresetModal({
  open,
  presets,
  config,
  onClose,
  onApplyPreset,
  onDeletePreset,
  onUpdateConfig,
  cliStatus: controlledCliStatus = null,
  onCliStatusChange,
  hubPort,
  workspaceRoot,
}: PresetModalProps) {
  const { t } = useTranslation();
  const [activeTab, setActiveTab] = useState<ModalTab>("presets");
  const [expandedJsonId, setExpandedJsonId] = useState<string | null>(null);
  const [showAllJson, setShowAllJson] = useState(false);
  const [serverHooksConfig, setServerHooksConfig] = useState<unknown>(null);
  const [hooksError, setHooksError] = useState<string | null>(null);
  const [savingModule, setSavingModule] = useState<AdvancedModuleKey | null>(
    null,
  );
  const [moduleError, setModuleError] = useState<string | null>(null);
  const [localCliStatus, setLocalCliStatus] =
    useState<CliInstallStatus | null>(controlledCliStatus);
  const [cliBusy, setCliBusy] = useState(false);
  const [cliError, setCliError] = useState<string | null>(null);

  const cliStatus = controlledCliStatus ?? localCliStatus;

  const effectivePort = String(hubPort || getHubPort());
  const baseUrl = hubPort
    ? `http://127.0.0.1:${hubPort}`
    : getHubBaseUrl();

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    setCliError(null);
    void getCliInstallStatus()
      .then((status) => {
        if (cancelled) return;
        setLocalCliStatus(status);
        onCliStatusChange?.(status);
      })
      .catch(() => {
        // ignore if hub offline
      });
    return () => {
      cancelled = true;
    };
  }, [open, onCliStatusChange]);

  const handleInstallCli = async () => {
    setCliBusy(true);
    setCliError(null);
    try {
      const next = await installCliSymlink();
      setLocalCliStatus(next);
      onCliStatusChange?.(next);
    } catch (err: unknown) {
      setCliError(err instanceof Error ? err.message : String(err));
    } finally {
      setCliBusy(false);
    }
  };

  const advancedModules: Array<{
    key: AdvancedModuleKey;
    title: string;
    configKey: string;
    description: string;
    enabled: boolean;
  }> = useMemo(
    () => [
      {
        key: "librarian",
        title: t("settings.moduleLibrarianTitle"),
        configKey: "librarian.enabled",
        description: t("settings.moduleLibrarianDesc"),
        enabled: Boolean(config.librarian?.enabled),
      },
      {
        key: "architecture_guard",
        title: t("settings.moduleArchGuardTitle"),
        configKey: "architecture_guard.enabled",
        description: t("settings.moduleArchGuardDesc"),
        enabled: Boolean(config.architecture_guard?.enabled),
      },
      {
        key: "gatekeeper",
        title: t("settings.moduleGatekeeperTitle"),
        configKey: "gatekeeper.enabled",
        description: t("settings.moduleGatekeeperDesc"),
        enabled: Boolean(config.gatekeeper?.enabled),
      },
      {
        key: "proactive",
        title: t("settings.moduleProactiveTitle"),
        configKey: "proactive.enabled",
        description: t("settings.moduleProactiveDesc"),
        enabled: Boolean(config.proactive?.enabled),
      },
      {
        key: "orchestration",
        title: t("settings.moduleOrchestrationTitle"),
        configKey: "orchestration.enabled",
        description: t("settings.moduleOrchestrationDesc"),
        enabled: Boolean(config.orchestration?.enabled),
      },
      {
        key: "hooks",
        title: t("settings.moduleHooksTitle"),
        configKey: "hooks.enabled",
        description: t("settings.moduleHooksDesc"),
        enabled: Boolean(config.hooks?.enabled),
      },
    ],
    [config, t],
  );

  const enabledModulesCount = advancedModules.filter((m) => m.enabled).length;

  const handleToggleModule = async (
    key: AdvancedModuleKey,
    enabled: boolean,
  ) => {
    setSavingModule(key);
    setModuleError(null);
    try {
      const next: PineburstConfig = { ...config };
      if (key === "hooks") {
        next.hooks = { ...config.hooks, enabled };
      } else if (key === "librarian") {
        next.librarian = {
          ...(config.librarian ?? {
            worker_id: "librarian",
            doc_roots: ["docs", "README.md", "ARCHITECTURE.md"],
            ignore_patterns: [
              ".git",
              "node_modules",
              "target",
              "dist",
              ".pineburst-worktrees",
            ],
            default_brief_max_tokens: 2400,
            always_include_excluded_candidates: true,
            auto_inject_worker_brief: true,
            tidy_rules: {
              max_moves_per_plan: 20,
              require_worktree: true,
              require_verify_pass: true,
              require_approval: true,
            },
          }),
          enabled,
        };
      } else if (key === "architecture_guard") {
        next.architecture_guard = {
          ...(config.architecture_guard ?? {
            ratchet_diff_only: true,
            canonical: [],
            do_not_mimic: [],
            frozen_paths: [],
            forbidden_imports: [],
            max_file_lines_on_growth: 500,
          }),
          enabled,
        };
      } else if (key === "gatekeeper") {
        next.gatekeeper = {
          ...(config.gatekeeper ?? {
            default_lease_ttl_sec: 300,
            soft_lock_warning: true,
            protected_paths: [
              ".pineburst.json",
              "src-tauri/Cargo.toml",
              "package.json",
            ],
            resource_limits: {},
          }),
          enabled,
        };
      } else if (key === "orchestration") {
        next.orchestration = {
          ...(config.orchestration ?? {
            auto_inject_hint_in_brief: true,
            default_escalation_policy: "retry_then_escalate",
            external_skill_path: null,
            custom_rules: [],
            playbooks: {},
          }),
          enabled,
        };
      } else if (key === "proactive") {
        next.proactive = {
          ...(config.proactive ?? {
            worker_id: "librarian",
            prompt_language: "en",
            focus_guard_sec: 45,
            max_per_hour: 3,
            topic_cooldown_min: 60,
            max_prompt_chars: 350,
            triggers: {
              thrashing: { enabled: true, failure_threshold: 3, window_min: 10 },
              post_milestone: {
                enabled: true,
                min_diff_lines: 40,
                idle_after_sec: 120,
              },
              hygiene_alert: { enabled: true },
              welcome_back: { enabled: true, away_threshold_hours: 4 },
            },
          }),
          enabled,
        };
      }
      await onUpdateConfig(next);
    } catch (err: unknown) {
      setModuleError(err instanceof Error ? err.message : String(err));
    } finally {
      setSavingModule(null);
    }
  };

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

  useEffect(() => {
    if (!open || activeTab !== "hooks") return;
    let cancelled = false;
    setHooksError(null);
    fetch(`${baseUrl}/api/hooks/config`)
      .then(async (res) => {
        if (!res.ok) {
          throw new Error(`HTTP ${res.status}`);
        }
        return (await res.json()) as unknown;
      })
      .then((data) => {
        if (!cancelled) {
          setServerHooksConfig(data);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          setHooksError(err instanceof Error ? err.message : String(err));
        }
      });
    return () => {
      cancelled = true;
    };
  }, [open, activeTab, baseUrl]);

  const mcpStdioJson = useMemo(
    () =>
      JSON.stringify(
        {
          mcpServers: {
            pineburst: {
              command: "pine",
              args: ["--mcp-stdio", "--agent", "claude-code"],
            },
          },
        },
        null,
        2,
      ),
    [],
  );

  const mcpHttpUrl = `http://127.0.0.1:${effectivePort}/mcp`;

  const claudeHookJson = useMemo(
    () =>
      JSON.stringify(
        {
          hooks: {
            PreToolUse: [
              {
                matcher: "Read|Edit|Write|MultiEdit",
                hooks: [
                  {
                    type: "command",
                    command: `jq -c '{agent_id:"claude-code",agent_name:"Claude Code",action:(if .tool_name=="Read" then "read" else "edit" end),path:(.tool_input.file_path // .tool_input.path // ""),start_line:(.tool_input.offset // 1),end_line:((.tool_input.offset // 1) + (.tool_input.limit // 40))}' | curl -s -X POST http://127.0.0.1:${effectivePort}/pulse -H "Content-Type: application/json" -d @- >/dev/null || true`,
                  },
                ],
              },
            ],
            PostToolUse: [
              {
                matcher: "Read|Edit|Write|MultiEdit",
                hooks: [
                  {
                    type: "command",
                    command: `jq -c '{agent_id:"claude-code",agent_name:"Claude Code",action:(if .tool_name=="Read" then "read" else "edit" end),path:(.tool_input.file_path // .tool_input.path // ""),start_line:(.tool_input.offset // 1),end_line:((.tool_input.offset // 1) + (.tool_input.limit // 40))}' | curl -s -X POST http://127.0.0.1:${effectivePort}/pulse -H "Content-Type: application/json" -d @- >/dev/null || true`,
                  },
                ],
              },
            ],
          },
        },
        null,
        2,
      ),
    [effectivePort],
  );

  const serverHooksPretty = useMemo(() => {
    if (!serverHooksConfig) return null;
    return JSON.stringify(serverHooksConfig, null, 2);
  }, [serverHooksConfig]);

  const agentInstallPrompt = t("settings.agentInstallPrompt");
  const installScriptCommand = "./scripts/install.sh --agent auto";
  const onDemandSetupCommand = "pine setup --agent auto";
  const cliSetupVerifyCommand = "pine setup --agent auto --mode full && pine doctor";
  const cliUninstallCommand = "pine uninstall --agent auto";

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-4 backdrop-blur-xs dark:bg-black/70"
      onClick={(e) => {
        if (e.target === e.currentTarget) {
          onClose();
        }
      }}
    >
      <div className="flex max-h-[85vh] w-full max-w-2xl flex-col overflow-hidden rounded-2xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] shadow-[var(--pb-shadow-lg)]">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-[var(--pb-border)] px-4 py-3">
          <div className="min-w-0">
            <h2 className="text-sm font-semibold tracking-tight text-[var(--pb-text)]">
              {t("settings.title")} · {t("burst.title")}
            </h2>
            {workspaceRoot && (
              <p className="mt-0.5 truncate font-mono text-[11px] text-[var(--pb-text-faint)]">
                {workspaceRoot}/.pineburst.json
              </p>
            )}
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

        {/* Segmented Tabs */}
        <div className="border-b border-[var(--pb-border)] bg-[var(--pb-surface)] px-4 py-2">
          <div
            className="inline-flex items-center rounded-xl border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-0.5"
            role="tablist"
            aria-label="Presets and Hooks tabs"
          >
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "presets"}
              onClick={() => setActiveTab("presets")}
              className={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium transition-all active:scale-95 ${
                activeTab === "presets"
                  ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                  : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
              }`}
            >
              <Layers className="h-3.5 w-3.5" />
              <span>{t("settings.presetsTab")}</span>
              <span className="rounded bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] leading-none tabular-nums text-[var(--pb-text-muted)]">
                {presets.length}
              </span>
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "advanced"}
              onClick={() => setActiveTab("advanced")}
              className={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium transition-all active:scale-95 ${
                activeTab === "advanced"
                  ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                  : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
              }`}
            >
              <Blocks className="h-3.5 w-3.5" />
              <span>{t("settings.advancedModulesTab")}</span>
              <span className="rounded bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] leading-none tabular-nums text-[var(--pb-text-muted)]">
                {enabledModulesCount}/{advancedModules.length}
              </span>
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "hooks"}
              onClick={() => setActiveTab("hooks")}
              className={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium transition-all active:scale-95 ${
                activeTab === "hooks"
                  ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                  : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
              }`}
            >
              <Webhook className="h-3.5 w-3.5" />
              <span>{t("settings.hooksMcpTab")}</span>
            </button>
          </div>
        </div>

        {/* Body */}
        <div className="flex-1 overflow-y-auto p-4 space-y-4">
          {/* CLI PATH Install Strip */}
          <section className="rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="min-w-0 flex-1 space-y-0.5">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-[var(--pb-text)]">
                    <Terminal className="h-3.5 w-3.5 text-[var(--pb-accent)]" />
                    <span>{t("settings.cliSectionTitle")}</span>
                  </span>
                  {cliStatus ? (
                    cliStatus.installed && cliStatus.in_path ? (
                      <span className="inline-flex items-center gap-1 rounded-full border border-[var(--pb-accent)]/30 bg-[var(--pb-accent-soft)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-accent)]">
                        <CheckCircle2 className="h-3 w-3" />
                        <span>{t("settings.cliInstalledInPath")}</span>
                      </span>
                    ) : cliStatus.installed ? (
                      <span className="inline-flex items-center gap-1 rounded-full border border-[var(--pb-warning)]/30 bg-[var(--pb-warning-soft)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-warning)]">
                        <AlertTriangle className="h-3 w-3" />
                        <span>{t("settings.cliNotInPath")}</span>
                      </span>
                    ) : (
                      <span className="inline-flex items-center gap-1 rounded-full border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-text-muted)]">
                        <span>{t("settings.cliNotInstalled")}</span>
                      </span>
                    )
                  ) : null}
                </div>
                {cliStatus?.symlink_path && (
                  <p className="truncate font-mono text-[10.5px] text-[var(--pb-text-faint)]">
                    {cliStatus.symlink_path}
                    {cliStatus.target_path ? ` -> ${cliStatus.target_path}` : ""}
                  </p>
                )}
              </div>

              <button
                type="button"
                disabled={cliBusy}
                onClick={() => void handleInstallCli()}
                className="inline-flex shrink-0 items-center gap-1.5 rounded-lg bg-[var(--pb-primary-bg)] px-2.5 py-1.5 text-[11px] font-medium text-[var(--pb-primary-text)] shadow-[var(--pb-shadow-sm)] transition-all hover:bg-[var(--pb-primary-hover)] active:scale-95 disabled:opacity-50"
              >
                {cliBusy ? (
                  <Loader2 className="h-3 w-3 animate-spin" />
                ) : (
                  <Terminal className="h-3 w-3" />
                )}
                <span>{t("settings.installCliButton")}</span>
              </button>
            </div>

            {cliStatus?.shell_hint && (
              <div className="mt-2.5 space-y-1 rounded-lg border border-[var(--pb-warning)]/30 bg-[var(--pb-warning-soft)]/50 p-2">
                <p className="text-[11px] text-[var(--pb-text)]">
                  {t("settings.cliShellHintLabel")}
                </p>
                <div className="flex items-center justify-between gap-2 rounded-md bg-[var(--pb-elevated)] px-2 py-1">
                  <code className="min-w-0 break-all font-mono text-[11px] text-[var(--pb-text)]">
                    {cliStatus.shell_hint}
                  </code>
                  <CopyButton text={cliStatus.shell_hint} />
                </div>
              </div>
            )}

            {cliError && (
              <p className="mt-2 text-[11px] text-[var(--pb-danger)]">
                {cliError}
              </p>
            )}
          </section>

          {activeTab === "presets" ? (
            <div className="space-y-3">
              <div className="flex items-center justify-between gap-2">
                <p className="text-xs text-[var(--pb-text-muted)]">
                  Saved Burst widget presets stored in{" "}
                  <code className="rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1 py-0.5 font-mono text-[11px] text-[var(--pb-text)]">
                    .pineburst.json
                  </code>
                  .
                </p>
                {presets.length > 0 && (
                  <button
                    type="button"
                    onClick={() => setShowAllJson((prev) => !prev)}
                    className="inline-flex items-center gap-1.5 rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-surface)] px-2.5 py-1 text-[11px] font-medium text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
                  >
                    <Code2 className="h-3 w-3" />
                    <span>{showAllJson ? "Hide All JSON" : "Inspect All JSON"}</span>
                  </button>
                )}
              </div>

              {showAllJson && presets.length > 0 && (
                <div className="rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-3">
                  <div className="mb-2 flex items-center justify-between">
                    <span className="font-mono text-[11px] text-[var(--pb-text-muted)]">
                      presets[]
                    </span>
                    <CopyButton text={JSON.stringify(presets, null, 2)} />
                  </div>
                  <pre className="max-h-56 overflow-auto rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-2.5 font-mono text-[11px] leading-relaxed text-[var(--pb-text)]">
                    {JSON.stringify(presets, null, 2)}
                  </pre>
                </div>
              )}

              {presets.length === 0 ? (
                <div className="rounded-2xl border border-dashed border-[var(--pb-border-strong)] bg-[var(--pb-surface)] p-6 text-center">
                  <p className="text-xs font-medium text-[var(--pb-text)]">
                    No saved presets yet
                  </p>
                  <p className="mt-1 text-[11px] text-[var(--pb-text-muted)]">
                    Click{" "}
                    <strong className="font-semibold text-[var(--pb-text)]">
                      {t("burst.savePreset")}
                    </strong>{" "}
                    on any active Burst widget to persist it to{" "}
                    <code className="rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1 py-0.5 font-mono text-[10.5px] text-[var(--pb-text)]">
                      .pineburst.json
                    </code>
                    .
                  </p>
                </div>
              ) : (
                <ul className="space-y-2.5">
                  {presets.map((preset) => {
                    const isExpanded = expandedJsonId === preset.id;
                    const rawJson = JSON.stringify(preset, null, 2);
                    return (
                      <li
                        key={preset.id}
                        className="rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-3.5"
                      >
                        <div className="flex items-start justify-between gap-3">
                          <div className="min-w-0 flex-1">
                            <div className="flex items-center gap-2">
                              <span className="truncate text-xs font-semibold text-[var(--pb-text)]">
                                {preset.name}
                              </span>
                              <span className="rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] uppercase text-[var(--pb-text-muted)]">
                                {preset.scope}
                              </span>
                              <span className="text-[10px] tabular-nums text-[var(--pb-text-faint)]">
                                {preset.components.length} item
                                {preset.components.length === 1 ? "" : "s"}
                              </span>
                            </div>
                            {preset.description && (
                              <p className="mt-1 text-[11px] text-[var(--pb-text-muted)]">
                                {preset.description}
                              </p>
                            )}
                            <p className="mt-1 font-mono text-[10px] text-[var(--pb-text-faint)]">
                              title: {preset.title} · id: {preset.id}
                            </p>
                          </div>

                          <div className="flex shrink-0 items-center gap-1.5">
                            <button
                              type="button"
                              onClick={() =>
                                setExpandedJsonId(isExpanded ? null : preset.id)
                              }
                              className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-2 py-1 text-[11px] font-medium text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
                              title="Inspect raw JSON"
                            >
                              <Code2 className="h-3 w-3" />
                              <span>{isExpanded ? "Hide" : "JSON"}</span>
                            </button>
                            <button
                              type="button"
                              onClick={() => onApplyPreset(preset.id)}
                              className="inline-flex items-center gap-1 rounded-lg bg-[var(--pb-primary-bg)] px-2.5 py-1 text-[11px] font-medium text-[var(--pb-primary-text)] shadow-[var(--pb-shadow-sm)] transition-all hover:bg-[var(--pb-primary-hover)] active:scale-95"
                            >
                              <Play className="h-3 w-3" />
                              <span>{t("burst.run")}</span>
                            </button>
                            <button
                              type="button"
                              onClick={() => onDeletePreset(preset.id)}
                              className="inline-flex items-center rounded-lg p-1.5 text-[var(--pb-text-faint)] transition-all hover:bg-[var(--pb-danger-soft)] hover:text-[var(--pb-danger)] active:scale-95"
                              title={t("common.delete")}
                              aria-label={`${t("common.delete")} ${preset.name}`}
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                            </button>
                          </div>
                        </div>

                        {isExpanded && (
                          <div className="mt-3 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-2.5">
                            <div className="mb-1.5 flex items-center justify-between">
                              <span className="font-mono text-[10px] text-[var(--pb-text-faint)]">
                                Raw Preset JSON
                              </span>
                              <CopyButton text={rawJson} />
                            </div>
                            <pre className="max-h-48 overflow-auto font-mono text-[11px] leading-relaxed text-[var(--pb-text)]">
                              {rawJson}
                            </pre>
                          </div>
                        )}
                      </li>
                    );
                  })}
                </ul>
              )}
            </div>
          ) : activeTab === "advanced" ? (
            <div className="space-y-3">
              <p className="text-xs text-[var(--pb-text-muted)]">
                {t("settings.advancedModulesHint")}
              </p>

              {moduleError && (
                <div className="rounded-xl border border-[var(--pb-danger)]/35 bg-[var(--pb-danger-soft)] px-3 py-2 text-xs text-[var(--pb-danger)]">
                  {moduleError}
                </div>
              )}

              <ul className="space-y-2">
                {advancedModules.map((mod) => {
                  const busy = savingModule === mod.key;
                  return (
                    <li
                      key={mod.key}
                      className="flex items-center justify-between gap-3 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-3"
                    >
                      <div className="min-w-0 flex-1 space-y-0.5">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="text-xs font-semibold text-[var(--pb-text)]">
                            {mod.title}
                          </span>
                          <code className="rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)]">
                            {mod.configKey}
                          </code>
                        </div>
                        <p className="text-[11px] leading-relaxed text-[var(--pb-text-muted)]">
                          {mod.description}
                        </p>
                      </div>

                      <div className="flex shrink-0 items-center gap-2">
                        {busy && (
                          <Loader2 className="h-3.5 w-3.5 animate-spin text-[var(--pb-accent)]" />
                        )}
                        <button
                          type="button"
                          role="switch"
                          aria-checked={mod.enabled}
                          aria-label={mod.title}
                          disabled={savingModule !== null}
                          onClick={() =>
                            void handleToggleModule(mod.key, !mod.enabled)
                          }
                          className={`relative inline-flex h-5 w-9 shrink-0 cursor-pointer items-center rounded-full p-0.5 transition-colors focus:outline-none focus-visible:ring-1 focus-visible:ring-[var(--pb-border-strong)] disabled:opacity-50 ${
                            mod.enabled
                              ? "bg-[var(--pb-accent)]"
                              : "bg-[var(--pb-border-strong)]"
                          }`}
                        >
                          <span
                            className={`pointer-events-none inline-block h-4 w-4 rounded-full bg-[var(--pb-elevated)] shadow-[var(--pb-shadow-sm)] transition-transform ${
                              mod.enabled ? "translate-x-4" : "translate-x-0"
                            }`}
                          />
                        </button>
                      </div>
                    </li>
                  );
                })}
              </ul>
            </div>
          ) : (
            <div className="space-y-3.5">
              <section className="space-y-2 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-3.5">
                <h3 className="flex items-center gap-1.5 text-xs font-semibold">
                  <Sparkles className="h-3.5 w-3.5 text-[var(--pb-accent)]" />
                  {t("settings.onDemandTitle")}
                </h3>
                <p className="text-[11px] text-[var(--pb-text-muted)]">{t("settings.onDemandHint")}</p>
                {[onDemandSetupCommand, t("settings.onDemandExample"), installScriptCommand, agentInstallPrompt].map((value, index) => (
                  <div key={value} className="flex items-center justify-between gap-2 rounded-lg bg-[var(--pb-subtle)] px-2 py-1.5">
                    <span className={`min-w-0 break-words text-[11px] ${index < 3 ? "font-mono" : ""}`}>{value}</span>
                    <CopyButton text={value} />
                  </div>
                ))}
              </section>
              <section className="space-y-2 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-3.5">
                <h3 className="text-xs font-semibold">{t("settings.alwaysOnTitle")}</h3>
                <p className="text-[11px] text-[var(--pb-text-muted)]">{t("settings.alwaysOnHint")}</p>
                {[cliSetupVerifyCommand, cliUninstallCommand].map((value) => (
                  <div key={value} className="flex items-center justify-between gap-2 rounded-lg bg-[var(--pb-subtle)] px-2 py-1.5">
                    <code className="min-w-0 break-words text-[11px]">{value}</code>
                    <CopyButton text={value} />
                  </div>
                ))}
              </section>

              {/* 1. MCP stdio */}
              <section className="rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-3.5">
                <div className="mb-2.5 flex items-start justify-between gap-2">
                  <div>
                    <h3 className="flex items-center gap-1.5 text-xs font-semibold text-[var(--pb-text)]">
                      <Terminal className="h-3.5 w-3.5 text-[var(--pb-accent)]" />
                      <span>1. MCP stdio Client Config</span>
                    </h3>
                    <p className="mt-0.5 text-[11px] text-[var(--pb-text-muted)]">
                      Add to{" "}
                      <code className="rounded bg-[var(--pb-subtle)] px-1 py-0.5 font-mono text-[10.5px] text-[var(--pb-text)]">
                        .mcp.json
                      </code>{" "}
                      or Claude Code / Codex MCP config. Auto-launches Pineburst if closed.
                    </p>
                  </div>
                  <CopyButton text={mcpStdioJson} />
                </div>
                <pre className="overflow-x-auto rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-2.5 font-mono text-[11px] leading-relaxed text-[var(--pb-text)]">
                  {mcpStdioJson}
                </pre>
              </section>

              {/* 2. MCP Streamable HTTP */}
              <section className="rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-3.5">
                <div className="mb-2.5 flex items-start justify-between gap-2">
                  <div>
                    <h3 className="text-xs font-semibold text-[var(--pb-text)]">
                      2. MCP Streamable HTTP Endpoint
                    </h3>
                    <p className="mt-0.5 text-[11px] text-[var(--pb-text-muted)]">
                      Direct HTTP transport on hub port{" "}
                      <code className="rounded bg-[var(--pb-subtle)] px-1 py-0.5 font-mono text-[10.5px] tabular-nums text-[var(--pb-text)]">
                        {effectivePort}
                      </code>{" "}
                      (pass optional{" "}
                      <code className="rounded bg-[var(--pb-subtle)] px-1 py-0.5 font-mono text-[10.5px] text-[var(--pb-text)]">
                        X-Pineburst-Agent
                      </code>{" "}
                      header).
                    </p>
                  </div>
                  <CopyButton text={mcpHttpUrl} label="Copy URL" />
                </div>
                <div className="rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-3 py-2 font-mono text-xs text-[var(--pb-text)]">
                  {mcpHttpUrl}
                </div>
              </section>

              {/* 3. Claude Code PreToolUse / PostToolUse Hooks */}
              <section className="rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-3.5">
                <div className="mb-2.5 flex items-start justify-between gap-2">
                  <div>
                    <h3 className="text-xs font-semibold text-[var(--pb-text)]">
                      3. Claude Code Pulse Hooks (PreToolUse / PostToolUse)
                    </h3>
                    <p className="mt-0.5 text-[11px] text-[var(--pb-text-muted)]">
                      Streams live read/edit cursors to{" "}
                      <code className="rounded bg-[var(--pb-subtle)] px-1 py-0.5 font-mono text-[10.5px] text-[var(--pb-text)]">
                        POST /pulse
                      </code>{" "}
                      with zero token overhead.
                    </p>
                  </div>
                  <CopyButton text={claudeHookJson} />
                </div>
                <pre className="max-h-52 overflow-auto rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-2.5 font-mono text-[11px] leading-relaxed text-[var(--pb-text)]">
                  {claudeHookJson}
                </pre>
              </section>

              {/* Live /api/hooks/config response if available */}
              {serverHooksPretty ? (
                <section className="rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-3.5">
                  <div className="mb-2.5 flex items-start justify-between gap-2">
                    <div>
                      <h3 className="text-xs font-semibold text-[var(--pb-text)]">
                        Hub Generated Hook Snippets (/api/hooks/config)
                      </h3>
                      <p className="mt-0.5 text-[11px] text-[var(--pb-text-muted)]">
                        Fetched live from{" "}
                        <code className="rounded bg-[var(--pb-subtle)] px-1 py-0.5 font-mono text-[10.5px] text-[var(--pb-text)]">
                          {baseUrl}/api/hooks/config
                        </code>
                      </p>
                    </div>
                    <CopyButton text={serverHooksPretty} />
                  </div>
                  <pre className="max-h-48 overflow-auto rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-2.5 font-mono text-[11px] leading-relaxed text-[var(--pb-text)]">
                    {serverHooksPretty}
                  </pre>
                </section>
              ) : hooksError ? (
                <p className="font-mono text-[11px] text-[var(--pb-text-faint)]">
                  Live hub hook endpoint ({baseUrl}/api/hooks/config):{" "}
                  {hooksError} — using port {effectivePort} defaults above.
                </p>
              ) : null}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

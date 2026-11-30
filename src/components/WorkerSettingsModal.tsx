import { X } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "../i18n";
import {
  detectEnvironment,
  listModels,
  registerWorker,
  removeModel,
  saveModel,
} from "../lib/api";
import type {
  EnvironmentDetectResult,
  ModelPreset,
  ModelScope,
  ModelView,
  WorkerConfig,
  WorkerView,
} from "../types/pineburst";
import {
  buildCliWorkerConfig,
  buildLocalServerWorkerConfig,
} from "../utils/workerDefaults";
export interface WorkerSettingsModalProps {
  open: boolean;
  workers: WorkerView[];
  initialWorkerId?: string | null;
  onClose: () => void;
}
export function WorkerSettingsModal({
  open,
  workers,
  initialWorkerId,
  onClose,
}: WorkerSettingsModalProps) {
  const { t } = useTranslation();
  const [detected, setDetected] = useState<EnvironmentDetectResult | null>(
      null,
    ),
    [draft, setDraft] = useState<WorkerConfig | null>(null),
    [busy, setBusy] = useState(false),
    [error, setError] = useState<string | null>(null),
    [models, setModels] = useState<ModelView[]>([]),
    [modelDraft, setModelDraft] = useState<ModelPreset | null>(null),
    [modelScope, setModelScope] = useState<ModelScope>("global"),
    [modelBusy, setModelBusy] = useState(false),
    [modelError, setModelError] = useState<string | null>(null);
  useEffect(() => {
    if (!open) return;
    let active = true;
    setError(null);
    setModelError(null);
    setDraft(workers.find((w) => w.id === initialWorkerId) ?? null);
    void listModels()
      .then((list) => {
        if (active) setModels(list);
      })
      .catch((e) => {
        if (active) setModelError(String(e));
      });
    void detectEnvironment()
      .then((d) => {
        if (active) setDetected(d);
      })
      .catch((e) => {
        if (active) setError(String(e));
      });
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", key);
    return () => {
      active = false;
      window.removeEventListener("keydown", key);
    };
  }, [open, initialWorkerId, onClose]);
  if (!open) return null;
  const openaiRunner =
    draft?.runner?.type === "openai_compatible" ? draft.runner : null;
  const cliModelRunner =
    modelDraft?.runner.type === "cli" ? modelDraft.runner : null;
  const apiModelRunner =
    modelDraft?.runner.type === "openai_compatible" ? modelDraft.runner : null;
  const candidates = [
    ...(detected?.cli_agents ?? []).map((a) =>
      buildCliWorkerConfig(a, detected?.suggested_verify_cmd?.command ?? null),
    ),
    ...(detected?.local_servers ?? []).map((s) =>
      buildLocalServerWorkerConfig(
        s,
        s.models[0] ?? "",
        detected?.suggested_verify_cmd?.command ?? null,
      ),
    ),
  ];
  const options = Array.from(
    new Map([...candidates, ...workers].map((w) => [w.id, w])).values(),
  );
  const input =
    "w-full rounded-md bg-[var(--pb-bg)] px-2 py-2 text-xs text-[var(--pb-text)] outline-none focus:ring-1 focus:ring-[var(--pb-accent)]";
  const blankModel = (): ModelPreset => ({
    id: "",
    display_name: "",
    runner: {
      type: "cli",
      command: "",
      args: ["run", "{{prompt}}"],
      cwd: null,
    },
    default_tier: "standard",
    model_family: null,
    verify_cmd: null,
    max_verify_retries: 0,
    enabled: true,
  });
  const refreshModels = async () => {
    setModels(await listModels());
  };
  const submitModel = async () => {
    if (!modelDraft) return;
    setModelBusy(true);
    setModelError(null);
    try {
      await saveModel(modelScope, modelDraft);
      await refreshModels();
      setModelDraft(null);
    } catch (e) {
      setModelError(String(e));
    } finally {
      setModelBusy(false);
    }
  };
  const deleteModel = async (model: ModelView) => {
    setModelBusy(true);
    setModelError(null);
    try {
      await removeModel(model.source, model.id);
      await refreshModels();
    } catch (e) {
      setModelError(String(e));
    } finally {
      setModelBusy(false);
    }
  };
  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4"
      onClick={onClose}
    >
      <section
        role="dialog"
        aria-modal="true"
        aria-label={t("refactor.workers")}
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-lg rounded-xl bg-[var(--pb-surface)] p-5 shadow-xl"
      >
        <div className="mb-4 flex items-center justify-between">
          <strong className="text-[var(--pb-text)]">
            {t("refactor.workers")}
          </strong>
          <button
            autoFocus
            type="button"
            onClick={onClose}
            aria-label={t("common.close")}
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        <select
          aria-label={t("refactor.detect")}
          value={draft?.id ?? ""}
          onChange={(e) =>
            setDraft(options.find((w) => w.id === e.target.value) ?? null)
          }
          className={input}
        >
          <option value="">{t("refactor.detect")}</option>
          {options.map((w) => (
            <option key={w.id} value={w.id}>
              {w.display_name}
            </option>
          ))}
        </select>
        {draft && (
          <form
            className="mt-3 space-y-3"
            onSubmit={async (e) => {
              e.preventDefault();
              setBusy(true);
              setError(null);
              try {
                await registerWorker(draft);
                onClose();
              } catch (e) {
                setError(String(e));
              } finally {
                setBusy(false);
              }
            }}
          >
            <label className="block space-y-1 text-xs text-[var(--pb-text-muted)]">
              {t("refactor.role")}
              <input
                className={input}
                value={draft.role}
                onChange={(e) => setDraft({ ...draft, role: e.target.value })}
              />
            </label>
            <label className="block space-y-1 text-xs text-[var(--pb-text-muted)]">
              {t("refactor.modelRunnerSource")}
              <select
                className={input}
                value={draft.model_id ? "model" : "inline"}
                onChange={(e) => {
                  if (e.target.value === "model") {
                    setDraft({
                      ...draft,
                      model_id: models[0]?.id ?? null,
                      runner: null,
                    });
                  } else {
                    setDraft({
                      ...draft,
                      model_id: null,
                      runner: draft.runner ?? {
                        type: "cli",
                        command: "",
                        args: ["run", "{{prompt}}"],
                        cwd: null,
                      },
                    });
                  }
                }}
              >
                <option value="inline">{t("refactor.modelInlineRunner")}</option>
                <option value="model">{t("refactor.modelPreset")}</option>
              </select>
            </label>
            {draft.model_id && (
              <label className="block space-y-1 text-xs text-[var(--pb-text-muted)]">
                {t("refactor.modelPreset")}
                <select
                  className={input}
                  value={draft.model_id ?? ""}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      model_id: e.target.value || null,
                    })
                  }
                >
                  <option value="">—</option>
                  {models.map((m) => (
                    <option key={`${m.source}:${m.id}`} value={m.id}>
                      {m.display_name} · {m.source}
                    </option>
                  ))}
                </select>
              </label>
            )}
            <label className="block space-y-1 text-xs text-[var(--pb-text-muted)]">
              {t("refactor.tier")}
              <select
                className={input}
                value={draft.tier ?? "standard"}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    tier: e.target.value as WorkerConfig["tier"],
                  })
                }
              >
                {["fast", "standard", "heavy"].map((x) => (
                  <option key={x}>{x}</option>
                ))}
              </select>
            </label>
            <label className="block space-y-1 text-xs text-[var(--pb-text-muted)]">
              {t("refactor.fallback")}
              <select
                className={input}
                value={draft.fallback_worker_id ?? ""}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    fallback_worker_id: e.target.value || null,
                  })
                }
              >
                <option value="">—</option>
                {workers
                  .filter((w) => w.id !== draft.id)
                  .map((w) => (
                    <option key={w.id} value={w.id}>
                      {w.display_name}
                    </option>
                  ))}
              </select>
            </label>
            <label className="block space-y-1 text-xs text-[var(--pb-text-muted)]">
              {t("refactor.verifyCommand")}
              <input
                className={input}
                value={draft.verify_cmd ?? ""}
                onChange={(e) =>
                  setDraft({ ...draft, verify_cmd: e.target.value || null })
                }
              />
            </label>
            {openaiRunner && (
              <select
                aria-label="Model"
                className={input}
                value={openaiRunner.model}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    runner: { ...openaiRunner, model: e.target.value },
                  })
                }
              >
                {(
                  detected?.local_servers.find((s) => s.id === draft.id)
                    ?.models ?? [openaiRunner.model]
                ).map((m) => (
                  <option key={m}>{m}</option>
                ))}
              </select>
            )}
            <label className="flex items-center gap-2 text-xs text-[var(--pb-text-muted)]">
              <input
                type="checkbox"
                checked={draft.enabled}
                onChange={(e) =>
                  setDraft({ ...draft, enabled: e.target.checked })
                }
              />
              {t("common.enabled")}
            </label>
            <button
              disabled={busy}
              className="rounded-md bg-[var(--pb-accent-soft)] px-3 py-2 text-xs text-[var(--pb-accent)] disabled:opacity-50"
            >
              {t("common.save")}
            </button>
          </form>
        )}
        <div className="mt-5 border-t border-[var(--pb-border)] pt-4">
          <div className="mb-2 flex items-center justify-between">
            <strong className="text-xs text-[var(--pb-text)]">
              {t("refactor.models")}
            </strong>
            <button
              type="button"
              className="rounded border border-[var(--pb-border)] px-2 py-1 text-[11px] text-[var(--pb-text)]"
              onClick={() => {
                setModelError(null);
                setModelScope("global");
                setModelDraft(blankModel());
              }}
            >
              {t("refactor.newModel")}
            </button>
          </div>
          <div className="space-y-1">
            {models.map((model) => (
              <div
                key={`${model.source}:${model.id}`}
                className="flex items-center justify-between gap-2 rounded border border-[var(--pb-border)] px-2 py-1.5 text-[11px]"
              >
                <div className="min-w-0">
                  <div className="truncate text-[var(--pb-text)]">
                    {model.display_name}
                  </div>
                  <div className="truncate font-mono text-[10px] text-[var(--pb-text-muted)]">
                    {model.id} · {model.source} · {model.default_tier ?? "standard"}
                  </div>
                </div>
                <div className="flex shrink-0 gap-1">
                  <button
                    type="button"
                    className="rounded border border-[var(--pb-border)] px-2 py-1"
                    onClick={() => {
                      const { source, ...preset } = model;
                      setModelScope(source);
                      setModelDraft(preset);
                      setModelError(null);
                    }}
                  >
                    {t("refactor.modelEdit")}
                  </button>
                  <button
                    type="button"
                    disabled={modelBusy}
                    className="rounded border border-[var(--pb-border)] px-2 py-1 text-[var(--pb-danger)] disabled:opacity-50"
                    onClick={() => void deleteModel(model)}
                  >
                    {t("refactor.modelRemove")}
                  </button>
                </div>
              </div>
            ))}
          </div>
          {modelDraft && (
            <div className="mt-3 space-y-2 rounded border border-[var(--pb-border)] p-2">
              <label className="block space-y-1 text-[11px] text-[var(--pb-text-muted)]">
                {t("refactor.modelScope")}
                <select
                  className={input}
                  value={modelScope}
                  onChange={(e) => setModelScope(e.target.value as ModelScope)}
                >
                  <option value="global">{t("refactor.modelGlobal")}</option>
                  <option value="workspace">{t("refactor.modelWorkspace")}</option>
                </select>
              </label>
              <div className="grid grid-cols-2 gap-2">
                <label className="block space-y-1 text-[11px] text-[var(--pb-text-muted)]">
                  {t("refactor.modelId")}
                  <input
                    className={input}
                    value={modelDraft.id}
                    onChange={(e) =>
                      setModelDraft({ ...modelDraft, id: e.target.value })
                    }
                  />
                </label>
                <label className="block space-y-1 text-[11px] text-[var(--pb-text-muted)]">
                  {t("refactor.modelDisplayName")}
                  <input
                    className={input}
                    value={modelDraft.display_name}
                    onChange={(e) =>
                      setModelDraft({
                        ...modelDraft,
                        display_name: e.target.value,
                      })
                    }
                  />
                </label>
              </div>
              <label className="block space-y-1 text-[11px] text-[var(--pb-text-muted)]">
                {t("refactor.modelRunnerType")}
                <select
                  className={input}
                  value={modelDraft.runner.type}
                  onChange={(e) =>
                    setModelDraft({
                      ...modelDraft,
                      runner:
                        e.target.value === "cli"
                          ? {
                              type: "cli",
                              command: "",
                              args: ["run", "{{prompt}}"],
                              cwd: null,
                            }
                          : {
                              type: "openai_compatible",
                              base_url: "",
                              model: "",
                              api_key_env: null,
                              system_prompt: null,
                            },
                    })
                  }
                >
                  <option value="cli">CLI</option>
                  <option value="openai_compatible">OpenAI-compatible</option>
                </select>
              </label>
              {cliModelRunner ? (
                <>
                  <label className="block space-y-1 text-[11px] text-[var(--pb-text-muted)]">
                    {t("refactor.modelCliCommand")}
                    <input
                      className={input}
                      value={cliModelRunner.command}
                      onChange={(e) =>
                        setModelDraft({
                          ...modelDraft,
                          runner: {
                            ...cliModelRunner,
                            command: e.target.value,
                          },
                        })
                      }
                    />
                  </label>
                  <label className="block space-y-1 text-[11px] text-[var(--pb-text-muted)]">
                    {t("refactor.modelCliArgs")}
                    <textarea
                      className={`${input} font-mono`}
                      rows={3}
                      value={(cliModelRunner.args ?? []).join("\n")}
                      onChange={(e) =>
                        setModelDraft({
                          ...modelDraft,
                          runner: {
                            ...cliModelRunner,
                            args: e.target.value.split("\n"),
                          },
                        })
                      }
                    />
                  </label>
                </>
              ) : apiModelRunner ? (
                <div className="grid grid-cols-2 gap-2">
                  <label className="block space-y-1 text-[11px] text-[var(--pb-text-muted)]">
                    {t("refactor.modelBaseUrl")}
                    <input
                      className={input}
                      value={apiModelRunner.base_url}
                      onChange={(e) =>
                        setModelDraft({
                          ...modelDraft,
                          runner: {
                            ...apiModelRunner,
                            base_url: e.target.value,
                          },
                        })
                      }
                    />
                  </label>
                  <label className="block space-y-1 text-[11px] text-[var(--pb-text-muted)]">
                    {t("refactor.modelField")}
                    <input
                      className={input}
                      value={apiModelRunner.model}
                      onChange={(e) =>
                        setModelDraft({
                          ...modelDraft,
                          runner: {
                            ...apiModelRunner,
                            model: e.target.value,
                          },
                        })
                      }
                    />
                  </label>
                </div>
              ) : null}
              <div className="grid grid-cols-2 gap-2">
                <label className="block space-y-1 text-[11px] text-[var(--pb-text-muted)]">
                  {t("refactor.modelDefaultTier")}
                  <select
                    className={input}
                    value={modelDraft.default_tier ?? "standard"}
                    onChange={(e) =>
                      setModelDraft({
                        ...modelDraft,
                        default_tier: e.target.value as ModelPreset["default_tier"],
                      })
                    }
                  >
                    {["fast", "standard", "heavy"].map((tier) => (
                      <option key={tier} value={tier}>
                        {tier}
                      </option>
                    ))}
                  </select>
                </label>
                <label className="block space-y-1 text-[11px] text-[var(--pb-text-muted)]">
                  {t("refactor.modelFamily")}
                  <input
                    className={input}
                    value={modelDraft.model_family ?? ""}
                    onChange={(e) =>
                      setModelDraft({
                        ...modelDraft,
                        model_family: e.target.value || null,
                      })
                    }
                  />
                </label>
              </div>
              <label className="block space-y-1 text-[11px] text-[var(--pb-text-muted)]">
                {t("refactor.modelDefaultVerify")}
                <input
                  className={input}
                  value={modelDraft.verify_cmd ?? ""}
                  onChange={(e) =>
                    setModelDraft({
                      ...modelDraft,
                      verify_cmd: e.target.value || null,
                    })
                  }
                />
              </label>
              <div className="flex gap-2">
                <button
                  type="button"
                  disabled={modelBusy}
                  className="rounded-md bg-[var(--pb-accent-soft)] px-3 py-2 text-xs text-[var(--pb-accent)] disabled:opacity-50"
                  onClick={() => void submitModel()}
                >
                  {t("refactor.modelSave")}
                </button>
                <button
                  type="button"
                  className="rounded-md border border-[var(--pb-border)] px-3 py-2 text-xs"
                  onClick={() => setModelDraft(null)}
                >
                  {t("refactor.modelCancel")}
                </button>
              </div>
            </div>
          )}
          {modelError && (
            <p role="alert" className="mt-2 text-xs text-[var(--pb-danger)]">
              {modelError}
            </p>
          )}
        </div>
        {error && (
          <p role="alert" className="mt-2 text-xs text-[var(--pb-danger)]">
            {error}
          </p>
        )}
      </section>
    </div>
  );
}

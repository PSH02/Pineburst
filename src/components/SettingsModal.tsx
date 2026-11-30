import { X } from "lucide-react";
import { useEffect, useState } from "react";
import { LOCALE_LABELS, useTranslation, type LocaleCode } from "../i18n";
import {
  getCliInstallStatus,
  installCliSymlink,
  listModels,
} from "../lib/api";
import { hubActions, useHubStoreSnapshot } from "../store/useHubStore";
import type {
  CliInstallStatus,
  ModelView,
  PineburstConfig,
} from "../types/pineburst";
import { useAgentCopyDefault } from "../utils/agentCopy";
export function SettingsModal({
  open,
  config,
  onClose,
  onSave,
}: {
  open: boolean;
  config: PineburstConfig;
  onClose: () => void;
  onSave: (cfg: PineburstConfig) => Promise<unknown>;
}) {
  const { t, locale, setLocale } = useTranslation();
  const { theme } = useHubStoreSnapshot();
  const [copy, setCopy] = useAgentCopyDefault();
  const [cli, setCli] = useState<CliInstallStatus | null>(null),
    [models, setModels] = useState<ModelView[]>([]),
    [busy, setBusy] = useState(false),
    [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (!open) return;
    void getCliInstallStatus()
      .then(setCli)
      .catch((e) => setError(String(e)));
    void listModels()
      .then(setModels)
      .catch((e) => setError(String(e)));
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [open, onClose]);
  if (!open) return null;
  async function perform(action: () => Promise<unknown>) {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  const row =
    "flex items-center justify-between gap-3 py-2 text-sm text-[var(--pb-text)]";
  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4"
      onClick={onClose}
    >
      <section
        role="dialog"
        aria-modal="true"
        aria-label={t("refactor.settings")}
        onClick={(e) => e.stopPropagation()}
        className="max-h-[90vh] w-full max-w-lg overflow-y-auto rounded-xl border border-[var(--pb-border)] bg-[var(--pb-surface)] p-5 shadow-xl"
      >
        <div className="mb-3 flex items-center justify-between">
          <h2 className="font-semibold text-[var(--pb-text)]">
            {t("refactor.settings")}
          </h2>
          <button autoFocus onClick={onClose} aria-label={t("common.close")}>
            <X className="h-4 w-4" />
          </button>
        </div>
        <label className={row}>
          {t("common.language")}
          <select
            value={locale}
            onChange={(e) => setLocale(e.target.value as LocaleCode)}
            className="rounded bg-[var(--pb-subtle)] p-1"
          >
            {(["en", "ko"] as const).map((l) => (
              <option key={l} value={l}>
                {LOCALE_LABELS[l]}
              </option>
            ))}
          </select>
        </label>
        <label className={row}>
          {t("refactor.darkTheme")}
          <input
            type="checkbox"
            checked={theme === "dark"}
            onChange={() => hubActions.toggleTheme()}
          />
        </label>
        <label className={row}>
          {t("copy.defaultEnabled")}
          <input
            type="checkbox"
            checked={copy}
            onChange={(e) => setCopy(e.target.checked)}
          />
        </label>
        {(["librarian", "semantic_graph", "architecture_guard"] as const).map(
          (key) => (
            <label key={key} className={row}>
              {t(`refactor.${key}`)}
              <input
                type="checkbox"
                disabled={busy}
                checked={config[key]?.enabled ?? false}
                onChange={(e) =>
                  void perform(() =>
                    onSave({
                      ...config,
                      [key]: { ...config[key], enabled: e.target.checked },
                    }),
                  )
                }
              />
            </label>
          ),
        )}
        {config.semantic_graph?.enabled && (
          <label className={row}>
            {t("refactor.semanticModel")}
            <select
              value={config.semantic_graph.model_id ?? ""}
              disabled={busy}
              onChange={(e) =>
                void perform(() =>
                  onSave({
                    ...config,
                    semantic_graph: {
                      ...config.semantic_graph!,
                      model_id: e.target.value || null,
                    },
                  }),
                )
              }
              className="rounded bg-[var(--pb-subtle)] p-1"
            >
              <option value="">{t("refactor.semanticModelAuto")}</option>
              {models.map((model) => (
                <option key={`${model.source}:${model.id}`} value={model.id}>
                  {model.display_name} · {model.source}
                </option>
              ))}
            </select>
          </label>
        )}
        <div className="mt-3 flex flex-wrap gap-2 text-xs">
          <button
            disabled={busy}
            onClick={() =>
              void perform(async () => {
                setCli(await installCliSymlink());
              })
            }
            className="rounded border border-[var(--pb-border)] px-3 py-2 text-[var(--pb-text)]"
          >
            {cli?.installed
              ? t("refactor.cliInstalled")
              : t("refactor.installCli")}
          </button>
          <button
            disabled={busy || !cli?.installed}
            onClick={() =>
              void perform(() =>
                hubActions.requestRunCommand({
                  label: t("refactor.connectAgents"),
                  command: "pine setup --agent auto --hooks",
                  cwd: undefined,
                }),
              )
            }
            className="rounded bg-[var(--pb-accent-soft)] px-3 py-2 text-[var(--pb-accent)]"
          >
            {t("refactor.connectAgents")}
          </button>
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

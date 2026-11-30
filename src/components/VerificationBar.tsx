import { Play } from "lucide-react";
import { useTranslation } from "../i18n";
import type { BurstWidget, RunCommandRequest } from "../types/pineburst";
export function VerificationBar({
  widgets,
  onRun,
}: {
  widgets: BurstWidget[];
  onRun: (req: RunCommandRequest) => void;
}) {
  const { t } = useTranslation();
  const levers = widgets.filter((w) => w.kind === "lever");
  if (!levers.length) return null;
  return (
    <div
      aria-label={t("refactor.verification")}
      className="flex shrink-0 items-center gap-1.5 overflow-x-auto border-b border-[var(--pb-border)] px-3 py-1"
    >
      <span className="shrink-0 text-[10px] text-[var(--pb-text-muted)]">
        {t("refactor.verification")}
      </span>
      {levers.flatMap((w) =>
        w.components
          .filter((c) => c.type === "button")
          .map((c) => (
            <button
              key={`${w.widget_id}:${c.id}`}
              type="button"
              onClick={() =>
                onRun({
                  widget_id: w.widget_id,
                  label: c.label,
                  command: c.command,
                  cwd: c.cwd,
                  destructive: c.destructive,
                })
              }
              className="inline-flex shrink-0 items-center gap-1 rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-2 py-0.5 text-[11px] text-[var(--pb-text)] hover:bg-[var(--pb-hover)]"
            >
              <Play className="h-3 w-3" />
              {c.label}
            </button>
          )),
      )}
    </div>
  );
}

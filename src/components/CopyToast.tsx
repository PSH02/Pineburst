import { Check,X } from "lucide-react";
import { useTranslation } from "../i18n";
import { dismissCopyToast,useCopyToast } from "../utils/agentCopy";

export function CopyToast() {
  const toast = useCopyToast();
  const { t } = useTranslation();

  if (!toast) {
    return null;
  }

  return (
    <div
      key={toast.id}
      role="status"
      aria-live="polite"
      className="pine-toast-enter fixed bottom-5 left-1/2 z-50 flex max-w-[90vw] -translate-x-1/2 items-center gap-2 rounded-full border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] px-3.5 py-1.5 text-xs font-medium text-[var(--pb-text)] shadow-[var(--pb-shadow-md)]"
    >
      <span className="flex h-4 w-4 shrink-0 items-center justify-center rounded-full bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]">
        <Check className="h-2.5 w-2.5" strokeWidth={2.75} />
      </span>
      <span className="truncate font-mono text-[11.5px]">
        {toast.customMessage ?? t("copy.toastLabel", { target: toast.target })}
      </span>
      <button
        type="button"
        onClick={dismissCopyToast}
        aria-label={t("common.close")}
        className="ml-0.5 rounded-full p-0.5 text-[var(--pb-text-faint)] transition-colors hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
      >
        <X className="h-3 w-3" />
      </button>
    </div>
  );
}

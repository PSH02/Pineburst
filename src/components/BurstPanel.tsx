import type { BurstWidget, RunCommandRequest } from "../types/pineburst";

interface BurstPanelProps {
  widgets: BurstWidget[];
  collapsed: boolean;
  onToggleCollapse: () => void;
  onRunCommand: (req: RunCommandRequest) => void;
  onClearWidget: (widgetId: string) => void;
  onOpenPresets: () => void;
}

export function BurstPanel({
  widgets,
  collapsed,
  onToggleCollapse,
  onRunCommand,
  onClearWidget,
  onOpenPresets,
}: BurstPanelProps) {
  if (collapsed) {
    return (
      <aside className="flex h-full w-10 shrink-0 flex-col items-center border-l border-zinc-800 bg-zinc-900/60 py-3">
        <button
          type="button"
          onClick={onToggleCollapse}
          className="text-xs text-zinc-400 hover:text-zinc-100"
          title="Expand Burst Panel"
        >
          &lt;&lt;
        </button>
      </aside>
    );
  }

  return (
    <aside className="flex h-full w-80 shrink-0 flex-col border-l border-zinc-800 bg-zinc-900/60">
      <div className="flex items-center justify-between border-b border-zinc-800 px-3 py-2.5">
        <span className="text-xs font-semibold uppercase tracking-wider text-zinc-400">
          Burst ({widgets.length})
        </span>
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={onOpenPresets}
            className="rounded border border-zinc-700 bg-zinc-800 px-2 py-0.5 text-xs text-zinc-300 hover:bg-zinc-700"
          >
            Presets
          </button>
          <button
            type="button"
            onClick={onToggleCollapse}
            className="rounded px-1.5 py-0.5 text-xs text-zinc-400 hover:text-zinc-100"
          >
            &gt;&gt;
          </button>
        </div>
      </div>

      <div className="flex-1 space-y-3 overflow-y-auto p-3">
        {widgets.length === 0 ? (
          <p className="text-xs text-zinc-500">
            No active Burst widgets. Agents can push contextual controls with{" "}
            <code className="text-emerald-400">pine_burst</code>.
          </p>
        ) : (
          widgets.map((widget) => (
            <div
              key={widget.widget_id}
              className="rounded-lg border border-zinc-800 bg-zinc-950/70 p-3"
            >
              <div className="mb-2 flex items-center justify-between">
                <span className="text-xs font-medium text-zinc-100">
                  {widget.title}
                </span>
                <button
                  type="button"
                  onClick={() => onClearWidget(widget.widget_id)}
                  className="text-[11px] text-zinc-500 hover:text-zinc-300"
                >
                  Clear
                </button>
              </div>
              <div className="space-y-2">
                {widget.components.map((comp, idx) =>
                  comp.type === "button" ? (
                    <button
                      key={`${comp.id}-${idx}`}
                      type="button"
                      onClick={() =>
                        onRunCommand({
                          widget_id: widget.widget_id,
                          label: comp.label,
                          command: comp.command,
                          cwd: comp.cwd ?? undefined,
                          destructive: comp.destructive,
                        })
                      }
                      className="w-full rounded bg-emerald-600/90 px-2.5 py-1.5 text-xs font-medium text-white hover:bg-emerald-500"
                    >
                      {comp.label}
                    </button>
                  ) : null,
                )}
              </div>
            </div>
          ))
        )}
      </div>
    </aside>
  );
}

import type { StreamRun } from "../types/pineburst";

interface StreamDrawerProps {
  open: boolean;
  streams: StreamRun[];
  activeStreamId: string | null;
  onToggleOpen: () => void;
  onSelectStream: (runId: string) => void;
  onCancelStream: (runId: string) => void;
}

export function StreamDrawer({
  open,
  streams,
  activeStreamId,
  onToggleOpen,
  onSelectStream,
  onCancelStream,
}: StreamDrawerProps) {
  const activeRun =
    streams.find((s) => s.run_id === activeStreamId) ?? streams[0] ?? null;

  return (
    <section
      className={`border-t border-zinc-800 bg-zinc-900/80 transition-all ${
        open ? "h-56" : "h-9"
      } flex shrink-0 flex-col`}
    >
      <div className="flex h-9 shrink-0 items-center justify-between border-b border-zinc-800 px-3">
        <div className="flex items-center gap-2 overflow-x-auto">
          <button
            type="button"
            onClick={onToggleOpen}
            className="text-xs font-semibold uppercase tracking-wider text-zinc-400 hover:text-zinc-100"
          >
            Stream ({streams.length})
          </button>
          {streams.map((run) => (
            <button
              key={run.run_id}
              type="button"
              onClick={() => {
                onSelectStream(run.run_id);
                if (!open) onToggleOpen();
              }}
              className={`rounded px-2 py-0.5 text-xs ${
                activeRun?.run_id === run.run_id
                  ? "bg-zinc-800 text-zinc-100"
                  : "text-zinc-400 hover:text-zinc-200"
              }`}
            >
              {run.label} ({run.status})
            </button>
          ))}
        </div>
        {activeRun?.status === "running" && (
          <button
            type="button"
            onClick={() => onCancelStream(activeRun.run_id)}
            className="rounded bg-red-600/80 px-2 py-0.5 text-xs text-white hover:bg-red-500"
          >
            Cancel
          </button>
        )}
      </div>

      {open && (
        <pre className="flex-1 overflow-auto bg-zinc-950 p-3 font-mono text-xs text-zinc-300">
          {activeRun
            ? activeRun.chunks.map((c) => c.line).join("\n") ||
              `$ ${activeRun.command}`
            : "No command runs yet."}
        </pre>
      )}
    </section>
  );
}
